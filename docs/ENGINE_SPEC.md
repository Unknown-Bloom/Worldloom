# 引擎契约（产品总监冻结）

> 本文件定义 Agent 的输入输出形状与一拍（tick）的执行顺序。模块实现必须遵守；
> 需要变更时先改本文件，并在 `docs/ARCHITECTURE.md` 记录影响。

## 1. 一拍（tick）的顺序

```
1  ContextBuilder.build(world, chapter)            纯 Rust，预算内装配
2  Showrunner  → Beat                              LLM
3  自治闸门：需要新主要角色 / 重大转折 → 暂停等人   Rust
4  Actor × N 并行、互相隔离 → Intent[]              LLM
5  Dice：由 (world_id, chapter, beat) 派生种子      Rust，LLM 不得决定成败
6  Arbiter(Beat, Intent[], Dice) → Outcome          LLM，只能在既定结果内叙述
7  Writer(Beat, Outcome, StyleSample) → Draft       LLM
8  L0/L1 Lint → Violation[]                         Rust，0 token，不阻断
9  Critic 与 Auditor 并行                           LLM
10 Advocate 针对每条 Issue                          LLM
11 Judge：四道确定性门                              Rust，无 LLM，唯一有权定案
12 blocker → 带约束重写（≤2 次）→ 回到 7
12.5 Producer 终审 → approve / revise / block（LLM，不参与前面的协作）
13 Archivist(Draft, Context) → Delta                LLM
14 apply_delta → 校验 → 落库章节 + 快照             Rust
15 事件：log / progress / chapter_created
```

**硬规则**

- 第 5 步的随机结果必须在调用 Arbiter 之前确定，并原样写进它的输入。禁止让模型"决定谁赢"。
- 第 11 步不允许 LLM 参与。争议项只能落到 `pending`，不能"我觉得还行"。
- 第 13 步的 Delta 必须通过 `wl-core` 的 `apply_delta` 校验；失败则该章标记 `needs_fix`，不落库状态。
- 任一步骤失败：保留已完成产物与断点，job 状态 `paused/error`，可续跑。

## 2. 公共信封

所有 Agent 请求都带：`task`（用于 Mock 路由与计费归因）、`schema`（JSON Schema）、
`system`、`user`。输出必须是单个 JSON 对象，禁止 Markdown 围栏（围栏由契约层兜底剥离）。

## 3. 各 Agent 的 JSON 形状

### Producer（控制台产品经理）
```json
{
  "reply": "先接住用户的意思，再说清下一步；不夸大、不声称已完成。",
  "decision": "execute",
  "suggestions": [
    {"kind": "expand_world", "label": "扩充「记忆税」", "detail": "补 3–5 条可查的规则，不改正文。",
     "assignee": "worldsmith", "auto": true,
     "params": {"instruction": "补完征收方式与逃避后果", "focus": "世界观"}},
    {"kind": "write", "label": "续写 1 章", "detail": "顺着当前节拍写，不急着铺开。",
     "assignee": "showrunner", "auto": false,
     "params": {"chapters": 1, "guidance": "围绕记忆税写一场交易冲突"}}
  ]
}
```
`kind ∈ {write, expand_world, review_issues, tune_style, freeform}`；
`assignee ∈ {showrunner, worldsmith, auditor, producer}`；
`decision ∈ {execute, ask, decline}`：`execute` 表示产品经理已决定开工，
`ask` 表示还要问用户，`decline` 表示现在不做。
Producer 给出任务单，宿主用 `wl_agents::delegate` 做确定性归一化：

- `params.instruction` → `expand_world`（Worldsmith）；`params.chapters/guidance` → `write`（Showrunner）；
- 模型写错 `kind`（例如把改设定写成 `freeform`）时，按 params / label / detail 反推真实类型；
- 用户点选建议后，前端把该建议回传给 `pm_chat`，由产品经理重新判断；
  只有它给出 `decision=execute`（或用户直接下命令）时，宿主才派发。
  `decision=ask/decline` 时只给回复，不启动任务。

设定任务永远走 `expand_world` / Worldsmith，Producer 不得自己改 canon，也不得声称已完成。

### Producer 终审（协作完成后）
```json
{
  "verdict": "revise",
  "reason": "结尾为了收束冲突，让角色放弃了自己一直坚持的目标。",
  "concerns": ["角色动机突然软化", "伏笔被草率回收"],
  "constraints": ["恢复角色对铜钱的执念，只解决眼前冲突", "不要提前回收名字线"]
}
```
`verdict ∈ {approve, revise, block}`。终审由 `producer_review` 独立调用，
不复用 PM 的对话上下文，也不参与前面 Agent 的互相说服；它只看成品、稽核问题与 Critic 意见。

- `approve`：继续归档；
- `revise`：最多 3 条硬约束，Writer 再写一次；重写后仍出现 blocker → 不落库，任务暂停；
- `block`：方向或 canon 不合格，不落库，任务暂停。

终审是产品级防线，不替代 Auditor 的事实判断与 Judge 的确定性四道门。

### Worldsmith（设定扩充）
```json
{
  "summary": "补齐记忆税的执行细节",
  "entities": [{"key":"tax_office","kind":"faction","name":"记忆税务局","one_liner":"...","sheet":{}}],
  "relations": [{"src":"tax_office","dst":"墨雨","kind":"covert_deal","label":"暗中交易","strength":0.4}],
  "facts": [{"subject":"tax_office","predicate":"规则","object":"每月十五称重","fact_type":"canon","locked":true}],
  "hooks": [{"title":"税局的秤","kind":"item","expected_payoff":"秤上残留的记忆暴露勾连"}]
}
```
Worldsmith 只提交新增项：不推进章节号、不覆盖已有 `(主体, 谓词)` 有效事实；
引用现有实体时可直接使用输入里的 id 或名称。

### Architect（开局）
```json
{
  "world_title": "记忆之城",
  "logline": "一座靠记忆交易的城市，抄写员被抹去了名字。",
  "entities": [
    {"key":"linzhao","kind":"character","name":"林昭","aliases":["抄写员"],
     "one_liner":"被抹去名字的抄写员","sheet":{"desire":"找回名字","fear":"彻底被遗忘","voice":"短句，少用形容词"}}
  ],
  "relations": [{"src":"linzhao","dst":"moyu","kind":"rival","label":"互相利用","strength":0.6}],
  "facts": [{"subject":"linzhao","predicate":"身份","object":"记忆交易所抄写员","fact_type":"canon","locked":true}],
  "hooks": [{"title":"名字的下落","kind":"identity","expected_payoff":"在档案库底层找到真名"}]
}
```
`key` 为 ASCII slug，由 Agent 层映射为 `char_<key>` / `loc_<key>` 等稳定 id。

### Casting
```json
{"needed": true, "reason": "需要一名掌握档案库钥匙的人",
 "character": {"key":"warden","kind":"character","name":"守档人","one_liner":"...","sheet":{...}}}
```

### Showrunner
```json
{"beat": {
  "chapter_goal": "让林昭第一次接触记忆交易的黑市",
  "conflict": "他必须卖掉一段关于母亲的记忆",
  "stakes": "卖掉后他将不再记得母亲的脸",
  "turn": "交易对手认出了他被抹去的名字",
  "cast": ["char_linzhao", "char_moyu"],
  "location": "loc_blackmarket",
  "hooks_to_advance": ["hook_name_search"],
  "forbidden": ["不要让墨雨直接说出真相"]
}}
```

### Actor（每个角色一次，输入互相隔离）
```json
{"intent": {
  "action": "把一枚旧铜钱推过桌面",
  "dialogue": "这段记忆，值多少？",
  "inner": "他不能让对方看出自己认得那枚钱",
  "target": "char_moyu",
  "deception": true,
  "wants": "套出对方知道的名字"
}}
```

### Arbiter（拿到已确定的骰子）
```json
{"outcome": {
  "events": [{"summary": "墨雨收下铜钱，却拒绝交易", "actors": ["char_linzhao","char_moyu"],
              "result": "partial", "consequence": "林昭暴露了自己在意那段记忆"}],
  "notes": "双方都留了后手"
}}
```
输入中的 `dice` 形如 `[{"check":"moyu_reads_linzhao","roll":37,"dc":55,"result":"fail"}]`，叙述不得与 result 矛盾。

### Writer
```json
{"chapter": {"title": "铜钱", "body_md": "……正文……", "scene_breaks": [3, 9]}}
```
正文 1800–2500 汉字，Markdown 仅用段落与 `---` 分场，不用标题层级。

### Critic
```json
{"scores": {"prose": 82, "dialogue": 76, "pacing": 80, "originality": 71},
 "ai_flavor": 24, "notes": ["第三段解释过多"], "verdict": "pass"}
```

### Auditor（只报引用行号，不写原文）
```json
{"issues": [{
  "code": "fact_conflict", "type": "fact_conflict", "confidence": 0.86,
  "claim": "林昭使用了尚未学会的'溯源术'",
  "evidence": [{"source_id": "chapter_13", "start_line": 42, "end_line": 44}],
  "conflicting_fact_ids": ["fact_0012"],
  "explanation": "第 9 章明确说溯源术需三年训练，林昭入门仅一月。",
  "suggested_fix": "改为他尝试失败，或补一段偷学铺垫"
}], "checked": ["timeline", "ability", "knowledge"]}
```
**evidence 只能给行号**；宿主切原文并逐字校验，失败即该条作废并记录 `bad_citation`。

### Advocate
```json
{"rebuttals": [{"issue_code": "fact_conflict", "verdict": "dismiss",
  "reason": "第 9 章的'三年'是墨雨骗他的说法，第 11 章已揭穿",
  "evidence": [{"source_id": "chapter_11", "start_line": 88, "end_line": 90}]}]}
```
`verdict ∈ {dismiss, uphold, uncertain}`；`uncertain` 是合法且鼓励的结论。

### Archivist
```json
{"delta": {
  "entities": [{"id":"char_linzhao","kind":"character","name":"林昭","aliases":[],"one_liner":"",
                "sheet":{},"status":"active","first_appearance_chapter":13}],
  "relations": [{"id":"rel_linzhao_moyu","src_id":"char_linzhao","dst_id":"char_moyu",
                 "kind":"rival","label":"互相利用","strength":0.65,"note":""}],
  "facts": {"upsert": [{"subject_id":"char_linzhao","predicate":"位置","object_text":"黑市",
                        "fact_type":"derived","confidence":0.9,"origin":"generated","locked":false}],
            "expire": []},
  "hooks": {"open": [], "advance": [{"id":"hook_name_search","note":"出现新线索"}],
            "defer": [], "resolve": [], "supersede": []},
  "summary": {"title":"铜钱","characters":["char_linzhao"],"events":["..."],
              "state_changes":["林昭欠墨雨一次"],"hook_activity":["名字线索推进"],
              "mood":"压抑","chapter_type":"推进"},
  "setting_changes": []
}}
```
**Archivist 不得**修改 canon、不得改写已 resolved 的 hook；违规由 `apply_delta` 拒绝。

### ImportExtract（每批 3–5 章）
```json
{"entities": [{"key":"linzhao","kind":"character","name":"林昭","aliases":["昭公子"],
               "one_liner":"...","sheet":{"age":"27","hair":"黑"},"first_chapter":1}],
 "facts": [{"subject":"linzhao","predicate":"发色","object":"黑","chapter":2,"fact_type":"derived","confidence":0.9}],
 "relations": [{"src":"linzhao","dst":"moyu","kind":"ally","label":"旧识","strength":0.5,"since_chapter":3}],
 "hooks": [{"title":"母亲留下的铜钱","kind":"item","start_chapter":1,"expected_payoff":"..."}]}
```

### Reconcile（对齐报告）
```json
{"conflicts": [{"kind":"attribute_conflict","entity":"林昭","field":"年龄",
  "from_setting":"24 岁","from_text":"27 岁","chapters":[2,7],"severity":"major"}],
 "duplicates": [{"names":["林昭","昭公子"],"reason":"同一人的尊称"}],
 "missing": ["设定提到'档案库'，正文未出现"]}
```

## 4. 自治闸门

| 档位 | 暂停条件 |
|---|---|
| `chapter_confirm` | 每章写完都停 |
| `semi_auto`（默认） | 引入新主要角色、重大转折（beat.turn 标记 major）、章节定稿前 |
| `full_auto` | 仅在 blocker 重写 2 次仍失败、预算超限、连续 3 章稽核失败时停 |

暂停必须落 `jobs.payload.step`，重启后从该步继续，不重跑已完成的 LLM 调用（结果已落 `agent_runs`）。

## 5. Mock 演示的硬要求

`wl demo` 不联网也能跑完整链路。Mock fixtures 由 `wl-agents::fixtures` 提供，
必须与上述 schema 完全一致，并且：

- 生成的 3 章正文互不重复，含真实中文段落
- Archivist 返回的 Delta 能连续通过 3 次 `apply_delta`
- 至少植入 1 条可被 L0 抓到的疲劳词、1 条 Auditor 语义问题（用于演示四门）
- 同一 seed 两次运行结果一致（可复现）

## 6. 验收（M5/M6/M7）

- `wl demo` 产出 3 章、≥12 实体、≥20 事实、≥4 伏笔，全部落库
- 跳章/非法 hook 在演示中被拒绝并打印
- 稽核：植入 8 处矛盾，召回 ≥6、误报 ≤2
- 杀进程重开，`wl resume` 从断点继续
