//! 离线 Mock fixtures（`wl demo` 不联网跑通全链路的关键，PLAN §5 硬要求）。
//!
//! 每个 task 对应一组 JSON 字符串，**与 [`crate::schema`] 逐字段匹配**。MockProvider 按
//! task 循环返回，因此：
//! - `writer` 给 3 篇不同章节正文（500–800 汉字），保证 3 章互不重复；
//! - `archivist` 给 3 条 delta，能连续 `apply_delta` 到第 1/2/3 章（第 1 条 open、
//!   第 2 条 advance、第 3 条 resolve）；
//! - `auditor` 的证据用**真实行号**（指向 `writer[0]` 的第 2 行，宿主切片必然非空）。

use std::collections::HashMap;

use serde_json::{json, Value};

fn s(v: Value) -> String {
    v.to_string()
}

fn body(paras: &[&str]) -> String {
    paras.join("\n")
}

/// 全部离线 fixtures。
pub fn mock_fixtures() -> HashMap<String, Vec<String>> {
    let mut m: HashMap<String, Vec<String>> = HashMap::new();

    m.insert("producer".into(), vec![producer()]);
    m.insert("producer_review".into(), vec![producer_review()]);
    m.insert("architect".into(), vec![architect()]);
    m.insert("worldsmith".into(), vec![worldsmith()]);
    m.insert("casting".into(), vec![casting()]);
    m.insert(
        "showrunner".into(),
        vec![showrunner_ch1(), showrunner_ch2(), showrunner_ch3()],
    );
    m.insert("actor".into(), vec![actor_a(), actor_b()]);
    m.insert("arbiter".into(), vec![arbiter()]);
    m.insert(
        "writer".into(),
        vec![writer_ch1(), writer_ch2(), writer_ch3()],
    );
    m.insert("critic".into(), vec![critic()]);
    m.insert("auditor".into(), vec![auditor()]);
    m.insert("advocate".into(), vec![advocate()]);
    m.insert(
        "archivist".into(),
        vec![archivist_ch1(), archivist_ch2(), archivist_ch3()],
    );
    m.insert("import_extract".into(), vec![import_extract()]);
    m.insert("reconcile".into(), vec![reconcile()]);

    m
}

fn producer() -> String {
    s(json!({
        "reply": "明白，你想先把世界本身养厚一点，而不是急着往下写。这样最稳：先把「记忆税」和「缄默会」的规矩补成能查的条文，再决定下一章让谁撞上它。要不要我先按这个方向扩充两条设定？",
        "decision": "ask",
        "suggestions": [
            {
                "kind": "expand_world",
                "label": "扩充「记忆税」与「缄默会」",
                "detail": "补 3–5 条可查的规则与相关地点，不改动现有正文。",
                "assignee": "worldsmith",
                "auto": false,
                "params": {
                    "instruction": "补完记忆税的征收方式、逃避后果，以及缄默会与档案库之间的制衡关系。",
                    "focus": "世界观"
                }
            },
            {
                "kind": "write",
                "label": "先续写 1 章试试",
                "detail": "用现在的设定写一章，看看读者能不能跟上。",
                "assignee": "showrunner",
                "auto": false,
                "params": { "chapters": 1, "guidance": "围绕记忆税写一场具体的交易冲突" }
            }
        ]
    }))
}

fn producer_review() -> String {
    s(json!({
        "verdict": "approve",
        "reason": "这一章推进了当前节拍，角色动机与既有 canon 一致，没有为了收束矛盾而偷偷改设定。",
        "concerns": ["结尾的钩子略安全，但可接受"],
        "constraints": []
    }))
}

fn worldsmith() -> String {
    s(json!({
        "summary": "补齐记忆税与缄默会的执行细节，让后续章节有可落地的规则冲突。",
        "entities": [
            {"key": "tax_office", "kind": "faction", "name": "记忆税务局",
             "one_liner": "按记忆重量抽税的灰色机构", "aliases": ["税局"],
             "sheet": {"规矩": "每月十五称重，欠税者以记忆抵缴"}},
            {"key": "tax_scale", "kind": "item", "name": "称忆秤",
             "one_liner": "称量记忆重量的铜秤", "aliases": [],
             "sheet": {"限制": "称过的记忆无法再回到原主"}}
        ],
        "relations": [
            {"src": "tax_office", "dst": "墨雨", "kind": "covert_deal", "label": "暗中交易", "strength": 0.4}
        ],
        "facts": [
            {"subject": "tax_office", "predicate": "规则", "object": "每月十五称重，欠税者以记忆抵缴", "fact_type": "canon", "locked": true},
            {"subject": "tax_scale", "predicate": "限制", "object": "称过的记忆无法再回到原主", "fact_type": "canon", "locked": true}
        ],
        "hooks": [
            {"title": "税局的称忆秤", "kind": "item", "expected_payoff": "秤上残留的记忆暴露税局与黑市的勾连"}
        ]
    }))
}

fn architect() -> String {
    s(json!({
        "world_title": "记忆之城",
        "logline": "一座靠记忆交易的城市，抄写员被抹去了名字。",
        "entities": [
            {"key":"linzhao","kind":"character","name":"林昭","aliases":["抄写员","阿昭"],
             "one_liner":"被抹去名字的抄写员","sheet":{"desire":"找回名字","fear":"彻底被遗忘","voice":"短句，少用形容词"}},
            {"key":"moyu","kind":"character","name":"墨雨","aliases":["守望者"],
             "one_liner":"黑市里收买记忆的女人","sheet":{"desire":"收集所有被卖掉的往事","fear":"被人记起","voice":"慢，带笑"}},
            {"key":"blackmarket","kind":"location","name":"黑市","aliases":["雾街"],
             "one_liner":"记忆交易的地下集市","sheet":{"rule":"只认记忆，不认钱"}},
            {"key":"archive","kind":"location","name":"档案库","aliases":[],
             "one_liner":"封存真名的高塔","sheet":{"rule":"名字一旦入库便不可取回"}},
            {"key":"copper_coin","kind":"item","name":"半枚铜钱","aliases":["铜钱"],
             "one_liner":"母亲留下的半枚旧钱","sheet":{"origin":"母亲遗物"}}
        ],
        "relations": [
            {"src":"linzhao","dst":"moyu","kind":"rival","label":"互相利用","strength":0.6},
            {"src":"linzhao","dst":"copper_coin","kind":"owns","label":"持有","strength":0.9}
        ],
        "facts": [
            {"subject":"linzhao","predicate":"身份","object":"记忆交易所抄写员","fact_type":"canon","locked":true},
            {"subject":"blackmarket","predicate":"规则","object":"只认记忆不认钱","fact_type":"canon","locked":true}
        ],
        "hooks": [
            {"title":"名字的下落","kind":"identity","expected_payoff":"在档案库底层找到真名"},
            {"title":"铜钱的来历","kind":"item","expected_payoff":"揭开母亲当年与黑市的交易"}
        ]
    }))
}

fn casting() -> String {
    s(json!({
        "needed": false,
        "reason": "现有林昭、墨雨已足以承担本章冲突，无需新增主要角色。",
        "character": null
    }))
}

fn showrunner_ch1() -> String {
    s(json!({"beat": {
        "chapter_goal": "让林昭第一次踏进记忆交易的黑市",
        "conflict": "他必须卖掉一段关于母亲的记忆，才换得到名字的线索",
        "stakes": "卖掉后他将不再记得母亲的脸",
        "turn": "交易对手墨雨认出了他被抹去的姓氏",
        "scenes": [
            "黑市入口：林昭用假记忆换入场资格",
            "摊位前：他挑出关于母亲的一段记忆估价",
            "讨价还价：墨雨试探他为何急着卖掉它",
            "成交前：墨雨看见铜钱，叫出他被抹去的姓"
        ],
        "cast": ["char_linzhao", "char_moyu"],
        "location": "loc_blackmarket",
        "hooks_to_advance": ["hook_name_search"],
        "forbidden": ["不要让墨雨直接说出真相", "不要提前揭开铜钱的来历"]
    }}))
}

fn showrunner_ch2() -> String {
    s(json!({"beat": {
        "chapter_goal": "让林昭潜入档案库寻找被涂改的名册",
        "conflict": "档案库只认记忆开门，他必须献出一段真实的往事",
        "stakes": "献错记忆会被永远困在库里",
        "turn": "他在名册上看到自己的名字被人为抹去",
        "scenes": [
            "档案库门外：林昭观察只认记忆的门",
            "门内走廊：他献出一段童年往事换取通行",
            "名册室：他在涂改痕迹里找自己的条目",
            "灯灭前：他看清名字被谁抹掉"
        ],
        "cast": ["char_linzhao"],
        "location": "loc_archive",
        "hooks_to_advance": ["hook_name_search"],
        "forbidden": ["不要在此时回收名字伏笔"]
    }}))
}

fn showrunner_ch3() -> String {
    s(json!({"beat": {
        "chapter_goal": "让林昭在档案库底层找回真名",
        "conflict": "取回真名要付出遗忘墨雨的代价",
        "stakes": "他将失去唯一记得他的人",
        "turn": "墨雨替他做了选择",
        "scenes": [
            "底层楼梯：两人听见档案库的呼吸声",
            "真名柜前：林昭必须交出关于墨雨的记忆",
            "僵持：墨雨先一步按下取回真名的机关",
            "出口：他记得自己的名字，却开始忘记她"
        ],
        "cast": ["char_linzhao", "char_moyu"],
        "location": "loc_archive",
        "hooks_to_advance": ["hook_name_search"],
        "forbidden": ["不要引入新角色"]
    }}))
}

fn actor_a() -> String {
    s(json!({"intent": {
        "action": "把半枚铜钱推过木面",
        "dialogue": "这段记忆，值多少？",
        "inner": "他不能让对方看出自己认得那枚钱",
        "target": "char_moyu",
        "deception": true,
        "wants": "套出对方知道的名字"
    }}))
}

fn actor_b() -> String {
    s(json!({"intent": {
        "action": "用秤盘称量那段记忆",
        "dialogue": "值多少，要看你愿意忘掉多少。",
        "inner": "这枚铜钱她见过，在很久以前",
        "target": "char_linzhao",
        "deception": false,
        "wants": "确认他是不是那个人"
    }}))
}

fn arbiter() -> String {
    s(json!({"outcome": {
        "events": [{
            "summary": "墨雨收下铜钱，却拒绝立刻交易",
            "actors": ["char_linzhao", "char_moyu"],
            "result": "partial",
            "consequence": "林昭暴露了自己在意那段记忆"
        }],
        "notes": "双方都留了后手"
    }}))
}

fn writer_ch1() -> String {
    let b = body(&[
        "雾从码头漫上来时，林昭把半枚铜钱压在袖口里，沿着湿滑的石阶走进黑市。灯火在人影间摇晃，他闻到了钱币发霉的气味，还有某种说不清的、属于旧日的甜腥。",
        "柜台后的女人抬眼看他一瞬，又低下头去拨算盘。没有人问他从哪里来。在这座城市，问来路是种冒犯，交易只认一件东西——你愿意交出哪一段记忆。",
        "林昭把铜钱推过木面。那枚钱边缘缺了一角，像被谁咬过。他说，这段记忆，值多少？声音很轻，轻得像怕惊动了什么。女人终于停下手，指尖在钱孔上停了一停。",
        "你确定要卖？她问。林昭没有回答。他记得母亲的脸，记得她煮粥时手腕上的旧伤，也记得那一夜的火光。可这些记忆正在褪色，像被雨水泡过的字，越看越模糊。",
        "女人收下铜钱，却把一只旧秤盘推到他面前。称的不是钱，是记忆的斤两。林昭忽然明白，自己并不是来卖，而是来换——换一个名字，换一个连他自己也快忘掉的姓名。",
        "雾更浓了。远处有人在低声咳嗽，像在提醒他什么。林昭把手缩回袖里，指腹还留着铜钱的凉意。他抬头望向黑市深处的那扇门，门后似乎有个人，正等着他走进去。",
        "他忽然想起许多年前，母亲也带他来过这样的地方。那时他还小，只记得母亲和某个看不见脸的人说了很久的话，最后把一样东西塞进了他的衣襟里。",
        "如今他终于明白那是什么。可他已经不记得母亲把东西藏在了哪里，只记得她说，等你长大了再打开。雾把这句话也一并吞了进去。",
    ]);
    s(json!({"chapter": {
        "title": "铜钱",
        "body_md": b,
        "scene_breaks": [3]
    }}))
}

fn writer_ch2() -> String {
    let b = body(&[
        "档案库的塔身没有窗，只有一圈一圈向上盘旋的石阶。林昭提着一盏快要燃尽的灯，数着自己的脚步，生怕数错了就会被库里的什么东西记住。",
        "守门人没有脸，只有一副声音。它说，开门要一段真实的往事，假的会被秤出来。林昭想起母亲煮粥的清晨，粥面上浮着一层薄薄的米油，他伸手去够，指尖被烫了一下。",
        "门开了。书架高得要仰起脖子才看得见顶，每一格都塞满了薄薄的木牌，木牌上刻着名字，名字下面是一行行被划去的字。他伸手抽出一块，灰尘在灯下浮起来，像一群惊起的飞蛾。",
        "那是他母亲的名字。名字下方，本该写着他的地方，只剩一道深得发黑的刻痕。他忽然明白，自己不是没有名字，而是有人特意把它刮掉了，刮得干干净净，还上了封蜡。",
        "灯在此时灭了。黑暗里，守门人的声音贴着他的耳朵说，你来的太晚了。林昭没有动，他把木牌贴在胸口，感觉到木头底下还残留着一点温度，像谁的手刚刚离开。",
        "他退到石阶上，背后的门缓缓合拢。塔外起了风，吹得他衣角翻卷。他低头看那块木牌，刻痕的边缘有一小截没有刮净的笔画，正是他姓氏的第一笔。",
        "他沿着书架往里走，脚下偶尔踩到碎木牌，发出清脆的响声。每响一次，头顶就有一格书架的灰尘簌簌落下，像有人在上面翻身。",
        "最里面一排木牌没有编号，只用红绳系着。他解开其中一根，看见牌子上刻着墨雨的名字，名字下面是一片空白，空白处被人用指甲反复划过。",
    ]);
    s(json!({"chapter": {
        "title": "档案库",
        "body_md": b,
        "scene_breaks": [3]
    }}))
}

fn writer_ch3() -> String {
    let b = body(&[
        "塔底比塔顶更冷。林昭把灯举高，看见一扇嵌进墙里的铁门，门上没有锁，只有一个凹进去的手印，大小恰好和他母亲的手一样。",
        "他把手按上去。铁门里传来很轻的、像水一样的声音，那是被收走的记忆在流动。他听见母亲在说话，说的却不是名字，而是一句叮嘱：别忘了回来的路。",
        "墨雨不知什么时候站在他身后。她没有提灯，脸在暗里看不真切。她说，取回名字，就要把记得你的人忘掉。这是规矩，谁也破不了。她的声音很平，平得让人心慌。",
        "林昭没有回头。他想起黑市那枚铜钱，想起秤盘，想起女人指尖在钱孔上停住的那一瞬。原来从那时起，这笔交易就已经开始，只是他一直以为自己在买，而不是在卖。",
        "他伸手按进手印。门开的刹那，一个名字涌进他的脑子里，滚烫而陌生，又熟悉得像自己的呼吸。他低声念了出来，声音在塔底回荡，惊起了不知藏在何处的尘埃。",
        "等他再回头，身后已经空了。只有一盏灯还立在地上，灯芯安静地烧着。他忽然想不起自己刚才在对谁说话，只觉得心口空了一块，那里原本该有一个人。",
        "他扶着石壁往外走，每一步都像踩在记忆的残余上。那些不属于他的往事从脚底漫上来，有别人的婚礼，别人的葬礼，别人的一声叹息。",
        "塔外天已经亮了。他把那块木牌攥在手里，木牌上只剩一个陌生的名字。他念了一遍，又念了一遍，直到确认这个名字确实属于自己，才慢慢走下台阶。",
    ]);
    s(json!({"chapter": {
        "title": "真名",
        "body_md": b,
        "scene_breaks": [3]
    }}))
}

fn critic() -> String {
    s(json!({
        "scores": {"prose": 82, "dialogue": 76, "pacing": 80, "originality": 74},
        "ai_flavor": 24,
        "notes": ["第三段解释略多，可删一句", "结尾钩子到位，但可再收半句"],
        "verdict": "pass"
    }))
}

/// Auditor 的语义问题：证据指向 `writer[0]` 第 2 行（非空），宿主切片必然通过。
fn auditor() -> String {
    s(json!({
        "issues": [{
            "code": "fact_conflict",
            "type": "fact_conflict",
            "confidence": 0.86,
            "claim": "林昭使用了尚未交代来源的旧秤盘知识",
            "evidence": [{"source_id": "ch1", "start_line": 2, "end_line": 2}],
            "conflicting_fact_ids": [],
            "explanation": "前文未交代林昭知晓记忆称量的规则，此处却一眼识破秤盘用途。",
            "suggested_fix": "补一句他曾在交易所见过类似器物，或改为由墨雨点破"
        }],
        "checked": ["timeline", "ability", "knowledge", "item"]
    }))
}

fn advocate() -> String {
    s(json!({"rebuttals": [{
        "issue_code": "fact_conflict",
        "verdict": "uphold",
        "reason": "正文确实未铺垫，属于知识越界。",
        "evidence": [{"source_id": "ch1", "start_line": 2, "end_line": 2}]
    }]}))
}

fn archivist_ch1() -> String {
    s(json!({"delta": {
        "entities": [],
        "relations": [],
        "facts": {"upsert": [{
            "subject_id": "char_linzhao", "predicate": "位置", "object_text": "黑市",
            "fact_type": "derived", "confidence": 0.9, "origin": "generated", "locked": false
        }], "expire": []},
        "hooks": {"open": [{
            "id": "hook_name_search", "title": "名字的下落", "kind": "identity",
            "expected_payoff": "在档案库底层找到真名", "notes": "",
            "depends_on": [], "pays_off_in_arc": null, "start_chapter": null
        }], "advance": [], "defer": [], "resolve": [], "supersede": []},
        "summary": {
            "title": "铜钱", "characters": ["char_linzhao", "char_moyu"],
            "events": ["林昭在黑市卖出一段记忆"], "state_changes": ["林昭欠墨雨一次"],
            "hook_activity": ["名字线索被首次提起"], "mood": "压抑", "chapter_type": "推进"
        },
        "setting_changes": []
    }}))
}

fn archivist_ch2() -> String {
    s(json!({"delta": {
        "entities": [],
        "relations": [],
        "facts": {"upsert": [{
            "subject_id": "char_linzhao", "predicate": "位置", "object_text": "档案库",
            "fact_type": "derived", "confidence": 0.9, "origin": "generated", "locked": false
        }], "expire": []},
        "hooks": {"open": [], "advance": [{
            "id": "hook_name_search", "note": "在名册上看到被涂改的一行"
        }], "defer": [], "resolve": [], "supersede": []},
        "summary": {
            "title": "档案库", "characters": ["char_linzhao"],
            "events": ["林昭潜入档案库"], "state_changes": ["林昭发现名字被刮去"],
            "hook_activity": ["名字线索推进"], "mood": "幽闭", "chapter_type": "推进"
        },
        "setting_changes": []
    }}))
}

fn archivist_ch3() -> String {
    s(json!({"delta": {
        "entities": [],
        "relations": [],
        "facts": {"upsert": [{
            "subject_id": "char_linzhao", "predicate": "位置", "object_text": "档案库底层",
            "fact_type": "derived", "confidence": 0.9, "origin": "generated", "locked": false
        }], "expire": []},
        "hooks": {"open": [], "advance": [], "defer": [], "resolve": [{
            "id": "hook_name_search", "resolution": "在档案库底层找回真名"
        }], "supersede": []},
        "summary": {
            "title": "真名", "characters": ["char_linzhao", "char_moyu"],
            "events": ["林昭取回真名，墨雨消失"], "state_changes": ["林昭忘了墨雨"],
            "hook_activity": ["名字伏笔回收"], "mood": "空落", "chapter_type": "收束"
        },
        "setting_changes": []
    }}))
}

fn import_extract() -> String {
    s(json!({
        "entities": [
            {"key":"linzhao","kind":"character","name":"林昭","aliases":["昭公子"],
             "one_liner":"被抹去名字的抄写员","sheet":{"age":"27"}},
            {"key":"archive","kind":"location","name":"档案库","aliases":[],
             "one_liner":"封存真名的高塔","sheet":{}}
        ],
        "facts": [
            {"subject":"linzhao","predicate":"发色","object":"黑","chapter":2,"fact_type":"derived","confidence":0.9},
            {"subject":"linzhao","predicate":"年龄","object":"二十七","chapter":3,"fact_type":"canon","confidence":0.95}
        ],
        "relations": [
            {"src":"linzhao","dst":"archive","kind":"linked","label":"曾潜入","strength":0.5}
        ],
        "hooks": [
            {"title":"母亲留下的铜钱","kind":"item","start_chapter":1,"expected_payoff":"揭开母亲旧事"}
        ]
    }))
}

fn reconcile() -> String {
    s(json!({
        "conflicts": [{
            "kind": "attribute_conflict", "entity": "林昭", "field": "年龄",
            "from_setting": "24 岁", "from_text": "27 岁",
            "chapters": [2, 7], "severity": "major"
        }],
        "duplicates": [
            {"names": ["林昭", "昭公子"], "reason": "同一人的尊称"}
        ],
        "missing": ["设定提到「档案库」，正文仅一笔带过"]
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema;
    use wl_llm::validate;

    #[test]
    fn every_fixture_matches_its_schema() {
        let fixtures = mock_fixtures();
        for (task, list) in &fixtures {
            let schema = schema::for_task(task);
            assert_ne!(schema, json!({"type": "object"}), "缺少 {task} 的 schema");
            for (i, raw) in list.iter().enumerate() {
                let value: Value = serde_json::from_str(raw)
                    .unwrap_or_else(|e| panic!("{task}[{i}] 不是合法 JSON: {e}"));
                validate(&schema, &value)
                    .unwrap_or_else(|errs| panic!("{task}[{i}] 违反 schema: {errs:?}"));
            }
        }
    }

    #[test]
    fn all_tasks_present() {
        let f = mock_fixtures();
        for task in [
            "producer",
            "architect",
            "worldsmith",
            "casting",
            "showrunner",
            "actor",
            "arbiter",
            "writer",
            "critic",
            "auditor",
            "advocate",
            "archivist",
            "import_extract",
            "reconcile",
        ] {
            assert!(f.contains_key(task), "缺少 task {task}");
        }
    }

    #[test]
    fn writers_are_distinct_and_in_range() {
        let f = mock_fixtures();
        let writers = f.get("writer").unwrap();
        assert!(writers.len() >= 3);
        let mut titles = std::collections::HashSet::new();
        let mut bodies = std::collections::HashSet::new();
        for raw in writers {
            let v: Value = serde_json::from_str(raw).unwrap();
            let title = v["chapter"]["title"].as_str().unwrap().to_string();
            let body = v["chapter"]["body_md"].as_str().unwrap().to_string();
            let len = body.chars().filter(|c| !c.is_whitespace()).count();
            assert!((500..=800).contains(&len), "chapter 字数 {len} 越界");
            titles.insert(title);
            bodies.insert(body);
        }
        assert_eq!(titles.len(), writers.len());
        assert_eq!(bodies.len(), writers.len());
    }

    #[test]
    fn auditor_citation_lands_on_nonempty_line() {
        let f = mock_fixtures();
        let w: Value = serde_json::from_str(&f["writer"][0]).unwrap();
        let text = w["chapter"]["body_md"].as_str().unwrap();
        let a: Value = serde_json::from_str(&f["auditor"][0]).unwrap();
        let ev = &a["issues"][0]["evidence"][0];
        let start = ev["start_line"].as_u64().unwrap() as usize;
        let end = ev["end_line"].as_u64().unwrap() as usize;
        let lines: Vec<&str> = text.lines().collect();
        assert!(start >= 1 && end <= lines.len());
        let quote = lines[start - 1..end].join("\n");
        assert!(!quote.trim().is_empty());
        assert!(text.contains(quote.trim()));
    }
}
