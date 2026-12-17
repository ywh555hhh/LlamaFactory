use super::*;
pub const DATA: &str = include_str!("../data/tasks.json");
pub fn tasks() -> Value {
    serde_json::from_str(DATA).unwrap()
}

pub fn body(suite: &Value, t: &Value, m: &[Value], n: usize) -> Value {
    let mut msgs = m.to_vec();
    if n > 0 {
        let mut history = String::from("历史工单已全部关闭，只办理中间的 T735。\n");
        for i in 0..=n {
            if i == n / 2 {
                history.push_str("【T735 待办】\n");
                history.push_str(t["prompt"].as_str().unwrap());
                history.push_str("\n【T735 结束】\n");
            }
            if i == n {
                break;
            }
            let row = [
                "表格统计退款，按门店升序",
                "安装旧版软件，用 notes.txt 自检",
                "会议资料使用 B.pdf 第 2 页",
                "设备 PR-24 报修，房间 B-308",
                "调整 Li 与 Wu 的周会到下午",
            ][i % 5];
            history.push_str(&format!(
                "H{} 已关闭 | 11月{}日 | {} | 批次 {}\n",
                10000 + i,
                1 + i % 28,
                row,
                (i * 41 + 7) % 913
            ));
        }
        history.push_str("档案结束。只处理 T735。");
        msgs[0]["content"] = json!(history);
    }
    json!({"model":"office","stream":true,"temperature":0,"max_tokens":512,"tools":t["tools"],"system":suite["system"],"messages":msgs})
}

pub fn size(c: &Client, s: &Value, t: &Value, m: &[Value], goal: i64) -> Res<usize> {
    if goal == 0 {
        return Ok(0);
    }
    let base = c.count(&body(s, t, m, 0))?;
    let mut n = ((goal - base) / 33).max(1);
    for _ in 0..10 {
        let count = c.count(&body(s, t, m, n as usize))?;
        if (count - goal).abs() <= 32 {
            return Ok(n as usize);
        }
        n = ((n as f64) * (goal - base) as f64 / (count - base).max(1) as f64)
            .round()
            .clamp(1., 5000.) as i64;
    }
    Err("unable to size prompt within 32 tokens".into())
}

pub fn reference(step: &Value, i: usize) -> Value {
    let mut v = vec![];
    if step["prefix"] != "" {
        v.push(json!({"type":"text","text":step["prefix"]}))
    }
    v.push(json!({"type":"tool_use","id":format!("toolu_{i}"),"name":step["name"],"input":step["input"]}));
    json!(v)
}
pub fn advance(history: &mut Vec<Value>, blocks: &Value, step: &Value) {
    let id = &blocks
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["type"] == "tool_use")
        .unwrap()["id"];
    history.push(json!({"role":"assistant","content":blocks}));
    history.push(json!({"role":"user","content":[{"type":"tool_result","tool_use_id":id,"content":step["result"]}]}));
}
fn same(step: &Value, input: &Value) -> bool {
    let mut a = input.clone();
    let mut b = step["input"].clone();
    if !a.is_object() {
        return false;
    }
    for v in [&mut a, &mut b] {
        if step["name"] == "create_event" {
            if let Some(p) = v.get_mut("people").and_then(Value::as_array_mut) {
                p.sort_by_key(Value::to_string)
            }
        }
        if step["name"] == "write_summary" {
            if let Some(rows) = v.get_mut("rows").and_then(Value::as_array_mut) {
                for row in rows {
                    if let Some(x) = row.get("total").and_then(Value::as_f64) {
                        row["total"] = json!(x);
                    }
                }
            }
        }
    }
    a == b
}
pub fn grade(step: Option<&Value>, r: &Value) -> Value {
    let content = r["content"].as_array().unwrap();
    let calls = content
        .iter()
        .filter(|b| b["type"] == "tool_use")
        .collect::<Vec<_>>();
    let text = content
        .iter()
        .any(|b| b["type"] == "text" && b["text"].as_str().is_some_and(|s| !s.trim().is_empty()));
    let named = step.is_some_and(|s| calls.len() == 1 && calls[0]["name"] == s["name"]);
    let why = if r["invalid"] == true {
        "malformed_json"
    } else if r["stop"] == "max_tokens" {
        "truncated"
    } else if let Some(s) = step {
        if calls.len() != 1 {
            "call_count"
        } else if !named {
            "wrong_tool"
        } else if r["stop"] != "tool_use" || !calls[0]["id"].as_str().is_some_and(|s| !s.is_empty())
        {
            "invalid_call"
        } else if !same(s, &calls[0]["input"]) {
            "wrong_args"
        } else {
            "ok"
        }
    } else if !calls.is_empty() || !text || r["stop"] != "end_turn" {
        "bad_close"
    } else {
        "ok"
    };
    json!({"pass":why=="ok","reason":why,"named":named})
}
