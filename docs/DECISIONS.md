# 实现决策记录

记录实现阶段对 PLAN 的偏离、以及计划里没写但必须现在定的技术选择。
每条都要能回答"为什么不按原计划"。

- 状态层：见 [`ARCHITECTURE.md`](ARCHITECTURE.md) §8（D1–D8）
- 引擎与调度：E1–E5
- 导入与切章：I1–I2
- 应用层：A1–A6

---

## 一、状态层

见 [`ARCHITECTURE.md`](ARCHITECTURE.md) §8（D1–D8），此处不重复。

---

## 二、引擎与调度

### E1 · 幻觉引用：丢弃并记录，而不是让整章失败

`apply_delta` 严格校验引用，任何不存在的实体都会让 delta 被拒。这在状态层是对的——
状态层不该替调用方猜。但接上真实模型后，Archivist 常给出"上一章才出现、本章尚未入库"的
实体名，整章因此回滚，代价过大。

处理放在 `wl-engine::map::sanitize`：在 delta 进入状态层之前，丢掉指向不存在实体的
关系与事实、丢掉未知的 hook 操作，并以上报日志的方式记录丢弃数量。
摘要里混进一个不存在的人名时，只把那个名字剔掉，不废掉整段摘要。

**界线**：只丢"引用不存在"，不动数值、不补默认值。真正越界的数值仍由状态层拒绝。

### E2 · 问题 id 必须带章节前缀

Judge 生成的 id 是 `iss_{seq}_{code}`，逐章自增，跨章必撞。
`namespace_issues(chapter_id, issues)` 统一加章节前缀；写入用
`replace_issues_for_chapter`（同事务内先删后插）——
重写一章后，旧问题不能残留在库里冒充新问题。

### E3 · 任一 Actor 失败即整拍失败

`join_all` 里只要有一个 Actor 返回 `Err`，本拍直接失败。
缺一个角色的意图，Arbiter 会替它编一个——那比失败更糟。

### E4 · 骰子先算，Arbiter 只能叙述

`roll(seed, chapter, check)` 用确定性 LCG，不依赖系统随机源。
同一存档重跑同一章，结果必须一致，否则"回到上一章重写"这个功能不成立。

### E5 · 成本预算默认不设上限

`budget_cny = 0.0` 表示不限。真实用户第一次使用时不知道一章要花多少钱，
先让它跑完并记账，再让用户按自己的账本设上限。

---

## 三、导入与切章

### I1 · 短章阈值自适应，而不是硬编码小阈值

`min_chapter_chars` 默认 800。真实长篇（每章 2000+ 字）需要这个下限去补掉零星的
几十字残章；但如果用户的书本来就是短章集（每章四五百字），按 800 贪心合并会把
**整本书压成一章**——早期演示稿就踩了这个坑。

`effective_threshold`：全书 ≥3 章且字数中位数低于阈值时，把阈值降到中位数，
并明确告警"按 N 字适配"。合并另有"单章不超过三倍阈值"的上限兜底。

### I2 · 切分告警要出现在界面上

告警原先只在 CLI 打印，前端 `ImportPreview` 类型里根本没有 `warnings` 字段。
已补：类型、导入页第二步的赭色提示条、演示数据。

---

## 四、应用层

### A1 · 明文 HTTP 在 release 也允许

应用要连的模型可能就在 `127.0.0.1:11434`（Ollama），也可能是局域网里另一台机器。
默认 `usesCleartextTraffic=false` 会让"自己家的模型"直接连不上。
选择放开明文，而不是要求用户给自己的本机服务配 HTTPS。

### A2 · 发布签名走 `keystore.properties`，不入库

`src-tauri/gen/android/keystore.properties` 与 `keystore/` 已加入 `.gitignore`。
文件缺失时构建回落为不签名，保证没有密钥的机器仍能出 debug 包。

### A3 · Android 依赖走国内镜像

本机到 `repo.maven.apache.org` / `plugins.gradle.org` 的 TLS 握手会被中断。
`~/.gradle/init.gradle` 把阿里云镜像排在 `pluginManagement`、`buildscript`、
`allprojects` 三处仓库的最前面——只配其中一处不够，AGP 与 kotlin 插件的 classpath
解析走的是 `buildscript` 那一份。

### A4 · 构建只出一个 ABI

交付用 `--target aarch64`：armeabi-v7a 用户已极少，四个 ABI 会让构建时间和包体翻几倍。
需要时再去掉该参数出 universal 包。

### A5 · 控制台的"待命"文案要跟着数据走

原先固定写"Showrunner 尚未选拍"，哪怕已经写完五章。改为按章节数与节拍卡推导。

### A6 · 统计口径必须和列表一致

世界页顶部"事实 4"而下面列表只有 3 条，用户只会认为统计坏了。
`WorldStats.facts` 改为只数当前成立的事实（`valid_until_chapter IS NULL`）；
"世界累计积累了多少知识"是另一个问题，将来另开字段，不复用这个口径。

### A7 · 第 0 章不是序章

导入基线里的实体 `first_appearance_chapter = 0`，界面曾显示"第 0 章登场"。
改为"导入时已在场"（详情面板写"导入基线"）。

### A8 · 失败必须冒泡到界面

`generate` 与 `import` 两条任务链都会 `emit("job://error")`，前端 `Console`/`Import`
均已监听：否则模型报错时进度条停在半途，用户只会以为"它还在写"。

### A9 · 设置保存收的是补丁，不是整份设置

前端与演示层一直按 `patch` 传（控制台只传 `generation.autonomy`），后端却要求整份
`Settings`，于是保存报"缺少字段"，而 Tauri 对参数错误返回的是字符串，
`(e as Error).message` 得到 `undefined`，界面就显示"保存失败：undefined"。

改为后端接收 JSON 补丁、递归合并后反序列化；界面上只改一个开关不必先读整份配置。
错误文案统一走 `errorText()`，字符串、`AppError` 对象、`Error` 都能落到一句话。

### A10 · 底部留白不能用 padding 简写

窄屏媒体查询里 `.wrap { padding: 0 16px }` 会在 `.page` 之后重置 `padding-bottom`，
360dp 宽的手机上 88px 底部留白直接归零，保存按钮正好压在底部导航下面。
改为 `padding-inline`，并给 `.page` 的留白补一条说明：简写会覆盖别的方向。

### A11 · "io error" 不算错误信息

`LlmError::Io` 原本是不带载荷的单元变体，连接被拒、DNS 失败、证书错误全都显示成
"io error"，用户和开发者都无从下手。改为 `Io(String)` 携带底层信息，
界面现在能显示 `网络请求失败：error sending request for url (http://127.0.0.1:11434/...)`。

### A12 · 连接测试等两分钟，等同于没有响应

`provider_test` 原本沿用生成任务的 Provider：单次 60 秒超时、超时再重试一次、5xx 还退避三次。
点一下「连接测试」，最坏要转两分钟才吐一句 "request timed out"——用户早就不看了。

拆成两套时限：生成任务 300 秒（两千字本来就要一分多钟，原来 60 秒偏紧），
连接测试 12 秒、连接 6 秒、**零重试**。按钮上同时显示已等待秒数。

### A13 · 探测失败必须说清「请求的是哪个地址」

错误处理里最有价值的信息不是错误码，而是 `https://api.deepseek.com/chat/completions` 这一行。
用户拿 DeepSeek 的 Key，点了「OpenAI 兼容」卡片，`pickProvider` 顺手把 base_url 重置成
OpenAI 官方地址，请求于是打到境外站点，在国网络里就是一段沉默。

预设里加 DeepSeek（国内直连）；切换预设时只替换「还是预设值或空着」的字段；
错误详情固定带 `请求地址 + 模型 + 提示`。

### A14 · 一个请求测不出问题，就拆成三步

「点了没反应」这条反馈本身没法排查：不知道是 DNS、证书、鉴权还是模型名。
改成三个独立命令，界面一步一亮：

1. `GET /models` —— 一次验完 DNS、TCP、TLS、鉴权，还能顺带核对模型名；
2. `GET /user/balance` —— DeepSeek 专属，余额为零时后面的 `POST` 必然 402；
3. `POST /chat/completions` —— 真正发一次最小对话。

哪一步红了，问题就定位在哪一层；第一步就红说明根本没出网，最后一步红才是模型/参数问题。

### A15 · Android 上不能用 rustls-platform-verifier

`reqwest` 0.13 的 `rustls` 特性默认走 `rustls-platform-verifier`。这个库在 Android 上
要求应用先调 `rustls_platform_verifier::android::init_with_env(...)`，没人调时它的
`global()` 直接 `expect("Expect rustls-platform-verifier to be initialized")`。
Tauri 不做这个初始化，于是：**桌面一切正常，安卓上第一次 HTTPS 请求就 panic**。
release 开了 `panic = "abort"`，表现就是点一下「连接测试」应用没了/没下文。

改为自己构造 `rustls::ClientConfig` + `webpki-roots`（随包携带 Mozilla 根证书），
用 `use_preconfigured_tls` 注入：所有平台同一套行为，不依赖 JNI，也不受系统根证书影响。
代价是企业中间人证书不再被信任——对本应用是可接受的取舍。

### A16 · DeepSeek 换模型了，旧配置要能自己活过来

2026 年 DeepSeek 的模型名换成 `deepseek-flash` / `deepseek-v4-pro`，`deepseek-chat`
已下线；Base URL 也统一写成 `https://api.deepseek.com`（不带 `/v1`）。
另外 V4 起**思考模式默认开启**，思考 token 会吃掉 `max_tokens` 预算——
一章两千字只给了 4096 token，开着思考会被截断。

设置读取时做一次归一：旧模型名映射到 `deepseek-flash`，`.../v1` 归到根地址；
请求体对 DeepSeek 显式带 `thinking: {"type":"disabled"}`（OpenAI 收到该字段会 400，故只对 DeepSeek 发）。

### A17 · 同一个请求里出现两个 Content-Type，严格网关回 415

`headers()` 手写了一个 `Content-Type: application/json`，`.json(body)` 里 reqwest 又会补一个
（它只在**没有**该头时才插入），而 `RequestBuilder::header` 是 `append` 不是替换。
线级抓包证实请求头就是这样两行：

```
content-type: application/json
content-type: application/json
```

桌面之所以一直看不出来：宽松的服务端取第一个值就算了。而 DeepSeek 前置的网关会把同名头
并成 `application/json, application/json`，`Mime` 解析失败 → 415 "Expected request with
`Content-Type: application/json`"，且只有 `POST` 受影响（`GET /models`、`GET /user/balance`
本来就不带 body，所以「鉴权通过、余额正常、对话补全固定 415」）。

改法：`Content-Type` 只由传输层设置一次（调用方 headers 里若已给出就不重复补），
不再用 `.json()`。回归测试 `transport::wire::post_sends_exactly_one_content_type`
开一个本地 TCP 监听数 `content-type:` 出现次数——这类头级问题只有看字节才抓得住。

顺带核对官方文档：`thinking: {"type": "disabled"}` 与 `max_tokens` 都还在，模型只有
`deepseek-flash` / `deepseek-v4-pro`；`frequency_penalty` / `presence_penalty` 已废弃，我们没发。

### A18 · 「Agent 跑完却什么都没发生」：开局链根本没接

新建世界只写一行 `worlds` 记录，`architect` 与 `casting` 在生产代码里**从未被调用**
（只有单元测试调）。于是第一次「开始」时世界是空壳：

1. Showrunner 面对空状态硬编节拍，`cast` 里全是 `char_xxx`；
2. 半自动闸门发现这些角色不存在 → 立刻暂停；
3. 暂停时 beat 没落库，控制台从章节 outline 反推节拍，反推不到就显示
   「Showrunner 尚未运行」—— 与日志里三个 Agent 都「完成」正好矛盾。

修三处：

- `run()` 进循环前先 `seed_scratch_world`：`entry_mode == scratch` 且实体为空时跑
  Architect，转成 `ImportOutput` 复用 `build_baseline` 落库（起点为零，`last_applied_chapter = 0`）。
- Showrunner 一返回就写 `worlds.config.last_beat`，暂停也有「下一拍要写什么」可看；
  `console_state` 优先读它，章节 outline 只作兜底。
- 闸门只拦「非全自动」；全自动下陌生的 cast 直接剔除，让这一拍先跑起来，
  理由文案顺带列出世界现有角色。

### A19 · 实体 id 是全局主键，两个世界都造出「林昭」就写不进去

`entities.id TEXT PRIMARY KEY`，而这些 id 由名字派生（`char_linzhao`、`fact_0000`、
`hook_name_search`）。多世界书架下第二个世界必撞，报 `UNIQUE constraint failed`。

SQLite 改不了主键，加 v2 迁移重建四张表（entities / relations / facts / hooks），
主键改成 `(world_id, id)`，数据原样搬过去。曾试图在 id 后缀里加世界命名空间绕开，
但那会让 `advance` 引用的伏笔 id 和 `open` 的不一致 —— 隔离该由主键负责，不该污染语义层。

### A20 · 章节落库要能原地重写

`insert_chapter` 原来是纯 INSERT，而引擎的顺序是「先插章节、再存状态」。状态保存失败
（比如上面的主键冲突）后重跑，同一章会撞 `UNIQUE(world_id, idx)`，任务再也推不动。
改成 `ON CONFLICT(world_id, idx) DO UPDATE`：断点续跑重写这一章，而不是卡死。
