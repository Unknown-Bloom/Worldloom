//! 各 Agent 输出对应的 JSON Schema（`wl-llm::contract` 的子集：type/properties/
//! required/items/enum/minimum/maximum…）。
//!
//! 设计取舍：schema **只强制顶层字段与关键类型**，不写 `additionalProperties:false`，
//! 给模型留出少量冗余空间，避免因一个无关字段触发整轮自愈烧钱。真正的一致性由
//! `wl-core` 的 `apply_delta` / `finalize` 兜底。

use serde_json::{json, Value};

fn string_array() -> Value {
    json!({"type": "array", "items": {"type": "string"}})
}

fn evidence_ref() -> Value {
    json!({
        "type": "object",
        "properties": {
            "source_id": {"type": "string"},
            "start_line": {"type": "integer", "minimum": 1},
            "end_line": {"type": "integer", "minimum": 1}
        }
    })
}

/// 按 task 取 schema。
pub fn for_task(task: &str) -> Value {
    match task {
        "producer" => producer(),
        "producer_review" => producer_review(),
        "architect" => architect(),
        "worldsmith" => worldsmith(),
        "casting" => casting(),
        "showrunner" => showrunner(),
        "actor" => actor(),
        "arbiter" => arbiter(),
        "writer" => writer(),
        "critic" => critic(),
        "auditor" => auditor(),
        "advocate" => advocate(),
        "archivist" => archivist(),
        "import_plan" => import_plan(),
        "chapter_split" => chapter_split(),
        "import_extract" => import_extract(),
        "reconcile" => reconcile(),
        _ => json!({"type": "object"}),
    }
}

/// 关系种子 schema（Architect / Worldsmith 共用）。
fn relation_seed() -> Value {
    json!({
        "type": "object",
        "required": ["src", "dst", "kind"],
        "properties": {
            "src": {"type": "string"},
            "dst": {"type": "string"},
            "kind": {"type": "string"},
            "label": {"type": "string"},
            "strength": {"type": "number", "minimum": 0, "maximum": 1}
        }
    })
}

/// 事实种子 schema（Architect / Worldsmith 共用）。
fn fact_seed() -> Value {
    json!({
        "type": "object",
        "required": ["subject", "predicate", "object"],
        "properties": {
            "subject": {"type": "string"},
            "predicate": {"type": "string"},
            "object": {"type": "string"},
            "fact_type": {"type": "string"},
            "locked": {"type": "boolean"}
        }
    })
}

/// 伏笔种子 schema（Architect / Worldsmith 共用）。
fn hook_seed() -> Value {
    json!({
        "type": "object",
        "required": ["title"],
        "properties": {
            "title": {"type": "string"},
            "kind": {"type": "string"},
            "expected_payoff": {"type": "string"}
        }
    })
}

/// Producer：控制台对话。
pub fn producer() -> Value {
    producer_with(4)
}

/// Producer：控制台对话；`max_suggestions` 由设置页的上限决定。
pub fn producer_with(max_suggestions: usize) -> Value {
    json!({
        "type": "object",
        "required": ["reply", "suggestions"],
        "properties": {
            "reply": {"type": "string"},
            "decision": {
                "type": "string",
                "enum": ["execute", "ask", "decline"]
            },
            "suggestions": {
                "type": "array",
                "maxItems": max_suggestions.max(1),
                "items": {
                    "type": "object",
                    "required": ["kind", "label", "detail"],
                    "properties": {
                        "kind": {
                            "type": "string",
                            "enum": ["write", "expand_world", "review_issues", "tune_style", "freeform"]
                        },
                        "label": {"type": "string"},
                        "detail": {"type": "string"},
                        "assignee": {
                            "type": "string",
                            "enum": ["showrunner", "worldsmith", "auditor", "producer", ""]
                        },
                        "auto": {"type": "boolean"},
                        "params": {
                            "type": "object",
                            "properties": {
                                "chapters": {"type": "integer", "minimum": 1, "maximum": 5},
                                "guidance": {"type": "string"},
                                "instruction": {"type": "string"},
                                "focus": {"type": "string"}
                            }
                        }
                    }
                }
            }
        }
    })
}

/// Producer 终审：只给产品判断，不改正文。
pub fn producer_review() -> Value {
    json!({
        "type": "object",
        "required": ["verdict", "reason"],
        "properties": {
            "verdict": {
                "type": "string",
                "enum": ["approve", "revise", "block"]
            },
            "reason": {"type": "string"},
            "concerns": string_array(),
            "constraints": string_array()
        }
    })
}

/// Worldsmith：按用户方向扩充设定。
pub fn worldsmith() -> Value {
    worldsmith_with(6)
}

/// Worldsmith：`max_entities` 由设置页的上限决定。
pub fn worldsmith_with(max_entities: usize) -> Value {
    json!({
        "type": "object",
        "required": ["summary", "entities"],
        "properties": {
            "summary": {"type": "string"},
            "entities": {
                "type": "array",
                "items": entity_seed(),
                "maxItems": max_entities.max(1)
            },
            "relations": {"type": "array", "items": relation_seed()},
            "facts": {"type": "array", "items": fact_seed()},
            "hooks": {"type": "array", "items": hook_seed()}
        }
    })
}

/// 实体种子 schema（archivist 的实体补丁另算）。
fn entity_seed() -> Value {
    json!({
        "type": "object",
        "required": ["key", "kind", "name"],
        "properties": {
            "key": {"type": "string"},
            "kind": {"type": "string"},
            "name": {"type": "string"},
            "aliases": string_array(),
            "one_liner": {"type": "string"},
            "sheet": {"type": "object"}
        }
    })
}

/// Architect。
pub fn architect() -> Value {
    json!({
        "type": "object",
        "required": ["world_title", "logline", "entities", "relations", "facts", "hooks"],
        "properties": {
            "world_title": {"type": "string"},
            "logline": {"type": "string"},
            "entities": {"type": "array", "items": entity_seed(), "minItems": 1},
            "relations": {"type": "array", "items": relation_seed()},
            "facts": {"type": "array", "items": fact_seed()},
            "hooks": {"type": "array", "items": hook_seed()}
        }
    })
}

/// Casting。
pub fn casting() -> Value {
    json!({
        "type": "object",
        "required": ["needed"],
        "properties": {
            "needed": {"type": "boolean"},
            "reason": {"type": "string"},
            "character": {"type": ["object", "null"], "properties": {
                "key": {"type": "string"},
                "kind": {"type": "string"},
                "name": {"type": "string"},
                "one_liner": {"type": "string"},
                "aliases": string_array(),
                "sheet": {"type": "object"}
            }}
        }
    })
}

/// Beat 结构。
fn beat() -> Value {
    json!({
        "type": "object",
        "required": ["chapter_goal", "conflict", "stakes", "turn"],
        "properties": {
            "chapter_goal": {"type": "string"},
            "conflict": {"type": "string"},
            "stakes": {"type": "string"},
            "turn": {"type": "string"},
            "scenes": {
                "type": "array",
                "items": {"type": "string"},
                "maxItems": 6
            },
            "cast": string_array(),
            "location": {"type": "string"},
            "hooks_to_advance": string_array(),
            "forbidden": string_array()
        }
    })
}

/// Showrunner。
pub fn showrunner() -> Value {
    json!({
        "type": "object",
        "required": ["beat"],
        "properties": {"beat": beat()}
    })
}

/// Actor。
pub fn actor() -> Value {
    json!({
        "type": "object",
        "required": ["intent"],
        "properties": {
            "intent": {
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": {"type": "string"},
                    "dialogue": {"type": "string"},
                    "inner": {"type": "string"},
                    "target": {"type": "string"},
                    "deception": {"type": "boolean"},
                    "wants": {"type": "string"}
                }
            }
        }
    })
}

/// Arbiter。
pub fn arbiter() -> Value {
    json!({
        "type": "object",
        "required": ["outcome"],
        "properties": {
            "outcome": {
                "type": "object",
                "required": ["events"],
                "properties": {
                    "events": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["summary", "result"],
                            "properties": {
                                "summary": {"type": "string"},
                                "actors": string_array(),
                                "result": {"type": "string"},
                                "consequence": {"type": "string"}
                            }
                        }
                    },
                    "notes": {"type": "string"}
                }
            }
        }
    })
}

/// Writer。
pub fn writer() -> Value {
    json!({
        "type": "object",
        "required": ["chapter"],
        "properties": {
            "chapter": {
                "type": "object",
                "required": ["title", "body_md"],
                "properties": {
                    "title": {"type": "string"},
                    "body_md": {"type": "string"},
                    "scene_breaks": {"type": "array", "items": {"type": "integer"}}
                }
            }
        }
    })
}

/// Critic。
pub fn critic() -> Value {
    json!({
        "type": "object",
        "required": ["scores", "verdict"],
        "properties": {
            "scores": {
                "type": "object",
                "required": ["prose", "dialogue", "pacing", "originality"],
                "properties": {
                    "prose": {"type": "integer", "minimum": 0, "maximum": 100},
                    "dialogue": {"type": "integer", "minimum": 0, "maximum": 100},
                    "pacing": {"type": "integer", "minimum": 0, "maximum": 100},
                    "originality": {"type": "integer", "minimum": 0, "maximum": 100}
                }
            },
            "ai_flavor": {"type": "integer", "minimum": 0, "maximum": 100},
            "notes": string_array(),
            "verdict": {"type": "string"}
        }
    })
}

/// Auditor。
pub fn auditor() -> Value {
    json!({
        "type": "object",
        "required": ["issues", "checked"],
        "properties": {
            "issues": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["code", "type", "claim", "confidence", "evidence"],
                    "properties": {
                        "code": {"type": "string"},
                        "type": {"type": "string"},
                        "confidence": {"type": "number", "minimum": 0, "maximum": 1},
                        "claim": {"type": "string"},
                        "evidence": {"type": "array", "items": evidence_ref()},
                        "conflicting_fact_ids": string_array(),
                        "explanation": {"type": "string"},
                        "suggested_fix": {"type": "string"}
                    }
                }
            },
            "checked": string_array()
        }
    })
}

/// Advocate。
pub fn advocate() -> Value {
    json!({
        "type": "object",
        "required": ["rebuttals"],
        "properties": {
            "rebuttals": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["issue_code", "verdict"],
                    "properties": {
                        "issue_code": {"type": "string"},
                        "verdict": {"type": "string", "enum": ["dismiss", "uphold", "uncertain"]},
                        "reason": {"type": "string"},
                        "evidence": {"type": "array", "items": evidence_ref()}
                    }
                }
            }
        }
    })
}

/// Archivist。
pub fn archivist() -> Value {
    let entity = json!({
        "type": "object",
        "required": ["id"],
        "properties": {
            "id": {"type": "string"},
            "kind": {"type": "string"},
            "name": {"type": "string"},
            "aliases": string_array(),
            "one_liner": {"type": "string"},
            "sheet": {"type": "object"},
            "status": {"type": ["string", "null"]},
            "first_appearance_chapter": {"type": ["integer", "null"]}
        }
    });
    let relation = json!({
        "type": "object",
        "required": ["id", "src_id", "dst_id"],
        "properties": {
            "id": {"type": "string"},
            "src_id": {"type": "string"},
            "dst_id": {"type": "string"},
            "kind": {"type": "string"},
            "label": {"type": "string"},
            "strength": {"type": "number"},
            "note": {"type": "string"}
        }
    });
    let fact = json!({
        "type": "object",
        "required": ["subject_id", "predicate", "object_text"],
        "properties": {
            "subject_id": {"type": "string"},
            "predicate": {"type": "string"},
            "object_text": {"type": "string"},
            "fact_type": {"type": "string"},
            "confidence": {"type": "number", "minimum": 0, "maximum": 1},
            "origin": {"type": "string"},
            "source_chapter": {"type": ["integer", "null"]},
            "locked": {"type": "boolean"}
        }
    });
    let hook_open = json!({
        "type": "object",
        "required": ["id", "title"],
        "properties": {
            "id": {"type": "string"},
            "title": {"type": "string"},
            "kind": {"type": "string"},
            "expected_payoff": {"type": "string"},
            "notes": {"type": "string"},
            "depends_on": string_array(),
            "pays_off_in_arc": {"type": ["string", "null"]},
            "start_chapter": {"type": ["integer", "null"]}
        }
    });
    let hook_advance = json!({"type": "object", "required": ["id"], "properties": {"id": {"type": "string"}, "note": {"type": "string"}}});
    let hook_defer = json!({"type": "object", "required": ["id"], "properties": {"id": {"type": "string"}, "reason": {"type": "string"}}});
    let hook_resolve = json!({"type": "object", "required": ["id"], "properties": {"id": {"type": "string"}, "resolution": {"type": "string"}}});
    let hook_supersede = json!({"type": "object", "required": ["id"], "properties": {"id": {"type": "string"}, "reason": {"type": "string"}, "replacement_id": {"type": ["string", "null"]}}});
    let summary = json!({
        "type": "object",
        "properties": {
            "title": {"type": "string"},
            "characters": string_array(),
            "events": string_array(),
            "state_changes": string_array(),
            "hook_activity": string_array(),
            "mood": {"type": "string"},
            "chapter_type": {"type": "string"}
        }
    });
    let setting_change = json!({
        "type": "object",
        "properties": {
            "entity_id": {"type": "string"},
            "field": {"type": "string"},
            "old_value": {"type": "string"},
            "new_value": {"type": "string"},
            "reason": {"type": "string"}
        }
    });
    json!({
        "type": "object",
        "required": ["delta"],
        "properties": {
            "delta": {
                "type": "object",
                "properties": {
                    "chapter": {"type": ["integer", "null"]},
                    "entities": {"type": "array", "items": entity},
                    "relations": {"type": "array", "items": relation},
                    "facts": {
                        "type": "object",
                        "properties": {
                            "upsert": {"type": "array", "items": fact},
                            "expire": {"type": "array", "items": {
                                "type": "object",
                                "properties": {
                                    "subject_id": {"type": ["string", "null"]},
                                    "predicate": {"type": ["string", "null"]}
                                }
                            }}
                        }
                    },
                    "hooks": {
                        "type": "object",
                        "properties": {
                            "open": {"type": "array", "items": hook_open},
                            "advance": {"type": "array", "items": hook_advance},
                            "defer": {"type": "array", "items": hook_defer},
                            "resolve": {"type": "array", "items": hook_resolve},
                            "supersede": {"type": "array", "items": hook_supersede}
                        }
                    },
                    "summary": {"type": ["object", "null"], "properties": summary["properties"].clone()},
                    "setting_changes": {"type": "array", "items": setting_change}
                }
            }
        }
    })
}

/// ImportPlan / Librarian。
pub fn import_plan() -> Value {
    json!({
        "type": "object",
        "required": ["title", "premise", "genre", "tags", "tone", "files", "notes"],
        "properties": {
            "title": {"type": "string"},
            "premise": {"type": "string"},
            "genre": {"type": "string"},
            "tags": {"type": "array", "items": {"type": "string"}},
            "tone": {"type": "string"},
            "notes": {"type": "string"},
            "files": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["path", "role", "reason"],
                    "properties": {
                        "path": {"type": "string"},
                        "role": {
                            "type": "string",
                            "enum": ["settings", "manuscript", "draft", "ignore"]
                        },
                        "reason": {"type": "string"}
                    }
                }
            }
        }
    })
}

/// ChapterSplit / Editor。
pub fn chapter_split() -> Value {
    json!({
        "type": "object",
        "required": ["chapters", "notes"],
        "properties": {
            "chapters": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["title", "start_line"],
                    "properties": {
                        "title": {"type": "string"},
                        "start_line": {"type": "integer", "minimum": 1},
                        "end_line": {"type": "integer", "minimum": 1},
                        "level": {"type": "integer", "minimum": 1, "maximum": 9}
                    }
                }
            },
            "notes": {"type": "string"}
        }
    })
}

/// 工具循环的一轮动作（不是最终切章结果）。
pub fn tool_action() -> Value {
    json!({
        "type": "object",
        "required": ["action"],
        "properties": {
            "thought": {"type": "string"},
            "action": {
                "type": "string",
                "enum": ["read_lines", "search_text", "finish"]
            },
            "args": {"type": "object"}
        }
    })
}

/// ImportExtract。
pub fn import_extract() -> Value {
    json!({
        "type": "object",
        "required": ["entities", "facts"],
        "properties": {
            "entities": {"type": "array", "items": entity_seed()},
            "facts": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["subject", "predicate", "object", "chapter"],
                    "properties": {
                        "subject": {"type": "string"},
                        "predicate": {"type": "string"},
                        "object": {"type": "string"},
                        "chapter": {"type": "integer", "minimum": 1},
                        "fact_type": {"type": "string"},
                        "confidence": {"type": "number", "minimum": 0, "maximum": 1}
                    }
                }
            },
            "relations": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["src", "dst", "kind"],
                    "properties": {
                        "src": {"type": "string"},
                        "dst": {"type": "string"},
                        "kind": {"type": "string"},
                        "label": {"type": "string"},
                        "strength": {"type": "number", "minimum": 0, "maximum": 1}
                    }
                }
            },
            "hooks": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["title", "start_chapter"],
                    "properties": {
                        "title": {"type": "string"},
                        "kind": {"type": "string"},
                        "start_chapter": {"type": "integer", "minimum": 1},
                        "expected_payoff": {"type": "string"}
                    }
                }
            }
        }
    })
}

/// Reconcile。
pub fn reconcile() -> Value {
    json!({
        "type": "object",
        "required": ["conflicts", "duplicates", "missing"],
        "properties": {
            "conflicts": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["kind", "entity", "field"],
                    "properties": {
                        "kind": {"type": "string"},
                        "entity": {"type": "string"},
                        "field": {"type": "string"},
                        "from_setting": {"type": "string"},
                        "from_text": {"type": "string"},
                        "chapters": {"type": "array", "items": {"type": "integer"}},
                        "severity": {"type": "string"}
                    }
                }
            },
            "duplicates": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "names": string_array(),
                        "reason": {"type": "string"}
                    }
                }
            },
            "missing": string_array()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_schemas_are_objects() {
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
            "import_plan",
            "chapter_split",
            "import_extract",
            "reconcile",
        ] {
            assert_eq!(for_task(task)["type"], json!("object"), "task {task}");
        }
    }
}
