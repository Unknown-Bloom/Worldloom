#!/usr/bin/env python3
"""用 GitHub 的 Git Data API 推送本地提交。

有些受限网络里 `github.com:443` 的 git 通道会被网关拦掉（表现为 502 或直接超时），
但 `api.github.com` 仍然可达。这个脚本走 REST API 建 blob / tree / commit，
最后把分支指针指过去，效果等同一个 fast-forward push。

用法：

    GH_TOKEN=<token> python3 scripts/push-via-api.py [--base <本地提交>]

默认 base 取 `origin` 远端分支当前指向的提交（必须本地也存在），
只推它之后的提交；远端为空时会先落一个占位提交激活对象库，
再把整套历史覆盖上去（占位提交随即变成不可达对象，不出现在历史里）。

退出时会比对远端 HEAD 的 tree 与本地 HEAD 的 tree，两者相等才算推送成功。
"""

from __future__ import annotations

import argparse
import base64
import os
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor

import requests


def git(*args: str) -> bytes:
    return subprocess.run(["git", *args], capture_output=True, check=True).stdout


def git_str(*args: str) -> str:
    return git(*args).decode().strip()


def api(session: requests.Session, method: str, url: str, **kwargs) -> requests.Response:
    last = ""
    for attempt in range(6):
        resp = session.request(method, url, timeout=90, **kwargs)
        if resp.status_code < 400:
            # 代理偶尔会返回 200 + 空响应/HTML，当成成功会在后面 json() 炸掉。
            if resp.text.strip() and "json" not in resp.headers.get("content-type", ""):
                last = f"{method} {url} -> 非 JSON 响应"
                time.sleep(1.5 * (attempt + 1))
                continue
            return resp
        last = f"{method} {url} -> {resp.status_code}: {resp.text[:300]}"
        if resp.status_code in (403, 429, 500, 502, 503, 504):
            time.sleep(1.5 * (attempt + 1))
            continue
        break
    raise SystemExit(last)


def tree_map(rev: str) -> dict[str, dict]:
    """路径 → {mode, sha}，只含普通文件。"""
    out = {}
    for record in git("ls-tree", "-r", "-z", rev).split(b"\0"):
        if not record:
            continue
        meta, path = record.split(b"\t", 1)
        mode, kind, sha = meta.decode().split()
        if kind == "blob":
            out[path.decode()] = {"mode": mode, "sha": sha}
    return out


def diff_paths(old: str | None, new: str) -> tuple[list[str], list[str]]:
    """返回 (变更路径, 删除路径)。old 为空表示与空树比较。"""
    if old is None:
        return list(tree_map(new)), []
    raw = git("diff-tree", "-r", "--no-commit-id", "--name-status", "-z", old, new)
    tokens = raw.split(b"\0")
    changed, deleted = [], []
    i = 0
    while i < len(tokens) and tokens[i]:
        status = tokens[i].decode()
        if status[0] in ("R", "C"):
            old_path, new_path = tokens[i + 1].decode(), tokens[i + 2].decode()
            deleted.append(old_path)
            changed.append(new_path)
            i += 3
        else:
            path = tokens[i + 1].decode()
            (deleted if status[0] == "D" else changed).append(path)
            i += 2
    return changed, deleted


class Pusher:
    def __init__(self, session: requests.Session, api_root: str, repo: str):
        self.session = session
        self.api = api_root
        self.repo = repo
        self.uploaded: set[str] = set()

    def upload(self, sha: str) -> None:
        if sha in self.uploaded:
            return
        body = base64.b64encode(git("cat-file", "blob", sha)).decode()
        api(
            self.session,
            "POST",
            f"{self.api}/repos/{self.repo}/git/blobs",
            json={"content": body, "encoding": "base64"},
        )
        self.uploaded.add(sha)

    def ensure_blobs(self, shas: list[str], label: str) -> None:
        pending = sorted({s for s in shas if s not in self.uploaded})
        if not pending:
            return
        print(f"[{label}] 上传 {len(pending)} 个 blob", flush=True)
        with ThreadPoolExecutor(max_workers=4) as pool:
            list(pool.map(self.upload, pending))

    def create_tree(self, entries: list[dict], base_tree: str | None) -> str:
        payload: dict = {"tree": entries}
        if base_tree:
            payload["base_tree"] = base_tree
        return api(
            self.session, "POST", f"{self.api}/repos/{self.repo}/git/trees", json=payload
        ).json()["sha"]

    def create_commit(self, message: str, tree: str, parents: list[str], who: dict) -> str:
        payload = {
            "message": message,
            "tree": tree,
            "parents": parents,
            "author": who,
            "committer": who,
        }
        return api(
            self.session, "POST", f"{self.api}/repos/{self.repo}/git/commits", json=payload
        ).json()["sha"]


def commit_message(rev: str) -> str:
    """取提交信息原文：`git log` 会额外补一个换行，导致重建出的 SHA 与本地不一致。"""
    raw = git("cat-file", "commit", rev)
    head, _, body = raw.partition(b"\n\n")
    if not body:
        raise SystemExit(f"无法解析提交对象 {rev}")
    return body.decode("utf-8")


def commit_author(rev: str) -> dict:
    raw = git_str("log", "-1", "--format=%an%x00%ae%x00%aI", rev).split("\0")
    return {"name": raw[0], "email": raw[1], "date": raw[2]}


def seed_empty(session, api_root, repo, branch) -> None:
    """空仓库不接受 blob/tree 写入（409），先落一个占位提交激活对象库。"""
    body = base64.b64encode(b"placeholder\n").decode()
    api(
        session,
        "PUT",
        f"{api_root}/repos/{repo}/contents/.worldloom-init",
        json={"message": "chore: 初始化仓库", "content": body, "branch": branch},
    )
    print("空仓库已激活")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--base", help="从该提交之后开始推（默认取远端当前指向）")
    parser.add_argument(
        "--from-root", action="store_true", help="忽略远端，从根提交重建整条历史（强制覆盖）"
    )
    parser.add_argument("--branch", default=None)
    parser.add_argument("--remote", default="origin")
    args = parser.parse_args()

    token = os.environ.get("GH_TOKEN")
    if not token:
        raise SystemExit("缺少 GH_TOKEN")

    url = git_str("remote", "get-url", args.remote)
    if "github.com" not in url:
        raise SystemExit(f"remote {args.remote} 不是 GitHub 地址：{url}")
    slug = url.split("github.com", 1)[1].lstrip(":/").removesuffix(".git").strip("/")
    branch = args.branch or git_str("rev-parse", "--abbrev-ref", "HEAD")

    session = requests.Session()
    session.headers.update(
        {
            "Authorization": f"Bearer {token}",
            "Accept": "application/vnd.github+json",
            "X-GitHub-Api-Version": "2022-11-28",
            "User-Agent": "worldloom-push",
        }
    )
    api_root = "https://api.github.com"
    pusher = Pusher(session, api_root, slug)

    head = git_str("rev-parse", "HEAD")
    remote_tip, remote_tree = None, None
    resp = None
    for attempt in range(8):
        try:
            resp = session.get(f"{api_root}/repos/{slug}/git/ref/heads/{branch}", timeout=30)
            if resp.status_code not in (500, 502, 503, 504):
                break
        except requests.RequestException:
            pass
        time.sleep(1.5 * (attempt + 1))
    if resp is None:
        raise SystemExit("读取远端分支超时")
    if resp.status_code == 200:
        remote_tip = resp.json()["object"]["sha"]
        detail = api(session, "GET", f"{api_root}/repos/{slug}/git/commits/{remote_tip}")
        remote_tree = detail.json()["tree"]["sha"]
    elif resp.status_code == 404:
        print("远端分支为空")
        seed_empty(session, api_root, slug, branch)
    else:
        raise SystemExit(f"读取远端分支失败 {resp.status_code}: {resp.text[:200]}")

    if args.from_root:
        base = None
        remote_tree = None
        print("从根提交重建整条历史")
    elif args.base:
        base = git_str("rev-parse", args.base)
    elif remote_tip and subprocess.run(
        ["git", "cat-file", "-e", remote_tip], capture_output=True
    ).returncode == 0:
        base = remote_tip
        if remote_tip != head:
            remote_tree = api(
                session, "GET", f"{api_root}/repos/{slug}/git/commits/{remote_tip}"
            ).json()["tree"]["sha"]
    else:
        base = None

    if base == head:
        print("远端已是最新")
        return 0

    if base:
        commits = git_str("rev-list", "--reverse", "--topo-order", f"{base}..HEAD").splitlines()
    else:
        commits = git_str("rev-list", "--reverse", "--topo-order", "HEAD").splitlines()
    if not commits:
        print("没有需要推送的提交")
        return 0

    print(f"仓库 {slug}｜分支 {branch}｜待推 {len(commits)} 个提交")

    # 父提交必须是远端已有的对象：本地提交经 API 重建后 SHA 与远端一致，
    # 但如果本地 base 与远端内容对不上，宁可停下也不覆盖。
    if base and remote_tip:
        local_base_tree = git_str("rev-parse", f"{base}^{{tree}}")
        if local_base_tree != remote_tree:
            raise SystemExit("本地 base 与远端内容不一致，拒绝推送")

    base_tree = remote_tree if base else None
    parent = remote_tip if base else None
    for idx, rev in enumerate(commits, 1):
        changed, deleted = diff_paths(base if idx == 1 else commits[idx - 2], rev)
        index = tree_map(rev)
        pusher.ensure_blobs([index[p]["sha"] for p in changed], rev[:8])
        entries = [
            {"path": p, "mode": index[p]["mode"], "type": "blob", "sha": index[p]["sha"]}
            for p in changed
        ]
        entries += [{"path": p, "mode": "100644", "type": "blob", "sha": None} for p in deleted]
        tree = pusher.create_tree(entries, base_tree)
        new_commit = pusher.create_commit(
            commit_message(rev), tree, [parent] if parent else [], commit_author(rev)
        )
        print(f"  {rev[:8]} → {new_commit[:8]}（{len(changed)} 改 {len(deleted)} 删）")
        base_tree, parent = tree, new_commit

    api(
        session,
        "PATCH",
        f"{api_root}/repos/{slug}/git/refs/heads/{branch}",
        json={"sha": parent, "force": True},
    )
    print(f"已更新 {branch} → {parent[:8]}")

    local_tree = git_str("rev-parse", "HEAD^{tree}")
    if local_tree == base_tree:
        print(f"校验通过：远端 tree = 本地 tree = {local_tree[:12]}")

        subprocess.run(
            ["git", "update-ref", f"refs/remotes/{args.remote}/{branch}", head], check=False
        )
        return 0
    print(f"校验失败：本地 {local_tree} / 远端 {base_tree}")
    return 1


if __name__ == "__main__":
    sys.exit(main())
