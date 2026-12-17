use super::*;
fn reply(content: Value) -> Value {
    json!({"content":content,"stop":"tool_use","invalid":false})
}
fn good(step: &Value, input: Value) -> bool {
    let mut v = reference(step, 0);
    v.as_array_mut().unwrap().last_mut().unwrap()["input"] = input;
    grade(Some(step), &reply(v))["pass"] == true
}
#[test]
fn gold_and_no_early_result() {
    let s = tasks();
    let mut count = 0;
    for task in s["tasks"].as_array().unwrap() {
        let mut m = vec![json!({"role":"user","content":task["prompt"]})];
        for (i, step) in task["steps"].as_array().unwrap().iter().enumerate() {
            count += 1;
            let q = body(&s, task, &m, 0);
            assert_eq!(q["messages"].as_array().unwrap().len(), 1 + 2 * i);
            assert!(!q
                .to_string()
                .contains(&serde_json::to_string(&step["result"]).unwrap()));
            let blocks = reference(step, i);
            assert_eq!(grade(Some(step), &reply(blocks.clone()))["pass"], true);
            advance(&mut m, &blocks, step);
            assert_eq!(
                m.last().unwrap()["content"][0]["tool_use_id"],
                format!("toolu_{i}")
            );
        }
    }
    assert_eq!(count, 11)
}
#[test]
fn excel_order_and_type() {
    let step = &tasks()["tasks"][0]["steps"][1];
    let mut a = step["input"].clone();
    a["rows"][0]["total"] = json!(340.0);
    assert!(good(step, a.clone()));
    a["rows"][0]["total"] = json!("340");
    assert!(!good(step, a));
    let mut b = step["input"].clone();
    b["rows"].as_array_mut().unwrap().swap(0, 1);
    assert!(!good(step, b))
}
#[test]
fn participant_order_only() {
    let step = &tasks()["tasks"][4]["steps"][1];
    let mut a = step["input"].clone();
    a["people"] = json!(["Wu", "He", "Li"]);
    assert!(good(step, a.clone()));
    a["people"] = json!(["Wu", "He", "Li", "Li"]);
    assert!(!good(step, a));
}
#[test]
fn disallow_shortcuts() {
    let s = tasks();
    let step = &s["tasks"][3]["steps"][1];
    let mut a = step["input"].clone();
    a["submit"] = json!(true);
    assert!(!good(step, a));
    let mut b = reference(step, 1);
    b[0]["name"] = json!("submit");
    assert_eq!(grade(Some(step), &reply(b.clone()))["reason"], "wrong_tool");
    assert_eq!(
        grade(Some(step), &reply(json!([b[0], b[0]])))["reason"],
        "call_count"
    );
    let txt = json!({"content":[{"type":"text","text":"已完成"}],"stop":"end_turn"});
    assert_eq!(grade(Some(step), &txt)["pass"], false);
    assert_eq!(grade(None, &txt)["pass"], true);
    assert_eq!(grade(None, &reply(b))["pass"], false);
}
#[test]
fn incomplete_stream_fails() {
    assert!(stream::parse(&[]).is_err());
    assert!(stream::parse(&[(1, "data: {\"type\":\"message_start\"}".into())]).is_err());
}
#[test]
fn sse_tool_is_not_text() {
    let events = [
        json!({"type":"message_start","message":{"usage":{"input_tokens":23}}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","name":"read_form","id":"t"}}),
        json!({"type":"content_block_delta","index":0,"delta":{"partial_json":"{"}}),
        json!({"type":"content_block_delta","index":0,"delta":{"partial_json":"}"}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":2}}),
        json!({"type":"message_stop"}),
    ];
    let mut lines = events
        .iter()
        .enumerate()
        .map(|(n, v)| (1000 * n as u64, format!("data: {v}")))
        .collect::<Vec<_>>();
    let r = stream::parse(&lines).unwrap();
    assert_eq!(r["text_ms"], Value::Null);
    assert_eq!(r["first_ms"], 1.0);
    assert_eq!(r["content"][0]["input"], json!({}));
    lines.remove(3);
    assert_eq!(stream::parse(&lines).unwrap()["invalid"], true);
}
