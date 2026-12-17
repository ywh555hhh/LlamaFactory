use super::*;
impl Client {
    fn post(&self, path: &str, body: &Value) -> Res<ureq::http::Response<ureq::Body>> {
        Ok(self
            .http
            .post(format!("{}/v1/{}", self.url, path))
            .header("x-api-key", &self.key)
            .header("anthropic-version", "2023-06-01")
            .header("content-type", "application/json")
            .header(
                "accept",
                if path == "messages" {
                    "text/event-stream"
                } else {
                    "application/json"
                },
            )
            .send(body.to_string().as_bytes())?)
    }
    pub fn ask(&self, body: &Value) -> Res<Vec<(u64, String)>> {
        let clock = Instant::now();
        let mut res = self.post("messages", body)?;
        let mut trace = Vec::new();
        for line in BufReader::new(res.body_mut().as_reader()).lines() {
            let line = line?;
            trace.push((clock.elapsed().as_micros() as u64, line));
        }
        Ok(trace)
    }
    pub fn count(&self, body: &Value) -> Res<i64> {
        let mut res = self.post("messages/count_tokens", body)?;
        let v: Value = serde_json::from_str(&res.body_mut().read_to_string()?)?;
        Ok(v["input_tokens"].as_i64().ok_or("count unavailable")?)
    }
}

pub fn parse(lines: &[(u64, String)]) -> Res<Value> {
    let mut blocks = Vec::<Value>::new();
    let mut first = None;
    let mut text = None;
    let mut end = None;
    let mut usage = Value::Null;
    let mut start = Value::Null;
    let mut timings = Value::Null;
    let mut reason = Value::Null;
    let mut invalid = false;
    let mut parts = String::new();
    let mut active = false;
    let mut prev = 0;
    for (us, line) in lines {
        if *us < prev {
            return Err("non-monotonic event clock".into());
        }
        prev = *us;
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let e: Value = serde_json::from_str(data.trim())?;
        let ms = *us as f64 / 1000.;
        match e["type"].as_str() {
            Some("message_start") => start = e["message"]["usage"].clone(),
            Some("content_block_start") => {
                if active || e["index"] != blocks.len() {
                    return Err("invalid block sequence".into());
                }
                active = true;
                let b = e["content_block"].clone();
                if b["type"] == "tool_use" && b["name"].as_str().is_some_and(|n| !n.is_empty()) {
                    first.get_or_insert(ms);
                }
                if b["text"].as_str().is_some_and(|s| !s.trim().is_empty()) {
                    first.get_or_insert(ms);
                    text.get_or_insert(ms);
                }
                blocks.push(b);
                parts.clear();
            }
            Some("content_block_delta") if active => {
                let d = &e["delta"];
                let b = blocks.last_mut().unwrap();
                if let Some(x) = d["text"].as_str() {
                    if !x.trim().is_empty() {
                        first.get_or_insert(ms);
                        text.get_or_insert(ms);
                    }
                    b["text"] = json!(format!("{}{}", b["text"].as_str().unwrap_or(""), x));
                } else if let Some(x) = d["partial_json"].as_str() {
                    parts.push_str(x);
                    if !x.trim().is_empty() {
                        first.get_or_insert(ms);
                    }
                }
            }
            Some("content_block_stop") if active => {
                active = false;
                if !parts.trim().is_empty() {
                    let b = blocks.last_mut().unwrap();
                    b["input"] = serde_json::from_str(&parts).unwrap_or_else(|_| {
                        invalid = true;
                        json!(parts)
                    });
                }
            }
            Some("message_delta") => {
                reason = e["delta"]["stop_reason"].clone();
                timings = e["timings"].clone();
                usage = e["usage"].clone();
            }
            Some("message_stop") => end = Some(ms),
            Some("ping") => (),
            _ => return Err(format!("unexpected event {e}").into()),
        }
    }
    if end.is_none() || start.is_null() || active || reason.is_null() {
        return Err("incomplete SSE".into());
    }
    Ok(
        json!({"content":blocks,"timings":timings,"stop":reason,"invalid":invalid,"first_ms":first,"text_ms":text,"e2e_ms":end,"start_usage":start,"usage":usage}),
    )
}
