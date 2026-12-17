include!("client.rs");
mod monitor;
mod stream;
mod suite;
use suite::*;
const FOUR: &str = "3605803b982cb64aead44f6c1b2ae36e3acdb41d8e46c8a94c6533bc4c67e597";
const ENGINE: &str = "623d1f00c4531e2bf5f23a54131297eb614f3c832444cf978b983caaf69c5f40";
fn hash(s: &str) -> String {
    format!("{:x}", Sha256::digest(s.as_bytes()))
}
fn write(p: &Path, x: &Value) -> Res<()> {
    fs::write(p, serde_json::to_vec_pretty(x)?)?;
    Ok(())
}
fn read(p: &Path) -> Res<Value> {
    Ok(serde_json::from_slice(&fs::read(p)?)?)
}
fn levels(profile: &str) -> Res<Vec<i64>> {
    match profile {
        "core" => Ok(vec![0]),
        "length" => Ok(vec![2048, 8192, 32768]),
        "long" => Ok(vec![65536, 100000]),
        _ => Err("expected core, length or long".into()),
    }
}
fn execute(dir: &Path, client: Option<&Client>) -> Res<Value> {
    let s = tasks();
    let meta = read(&dir.join("run.json"))?;
    if meta["suite_sha256"] != hash(DATA)
        || meta["engine"] != ENGINE
        || !(meta["weight"] == WEIGHT || meta["weight"] == FOUR)
    {
        return Err("suite or engine or weight mismatch".into());
    }
    let mut rows = Vec::new();
    let mut seq = 0;
    for goal in levels(meta["profile"].as_str().ok_or("missing profile")?)? {
        let modes = if goal == 0 {
            vec!["fixed", "chain"]
        } else {
            vec!["length"]
        };
        for mode in modes {
            for t in s["tasks"].as_array().unwrap() {
                let steps = t["steps"].as_array().unwrap();
                let mut msgs = vec![json!({"role":"user","content":t["prompt"]})];
                for i in 0..=steps.len() {
                    let step = steps.get(i);
                    if mode == "length" && i == 0 {
                        advance(&mut msgs, &reference(step.unwrap(), i), step.unwrap());
                        continue;
                    }
                    seq += 1;
                    let path = dir.join(format!("{seq:03}.json"));
                    let mut rec = if let Some(c) = client {
                        let n = size(c, &s, t, &msgs, goal)?;
                        let req = body(&s, t, &msgs, n);
                        let (lines, mem) = monitor::watch(|| c.ask(&req));
                        let r = json!({"task":t["id"],"mode":mode,"turn":i+1,"goal":goal,"history_rows":n,"request":req,"sha256":hash(&req.to_string()),"sse":lines?,"memory":mem});
                        write(&path, &r)?;
                        r
                    } else {
                        read(&path)?
                    };
                    let n = rec["history_rows"].as_u64().ok_or("no history count")? as usize;
                    if n > 5000
                        || (n == 0) != (goal == 0)
                        || rec["task"] != t["id"]
                        || rec["mode"] != mode
                        || rec["turn"] != i + 1
                        || rec["goal"] != goal
                        || rec["request"] != body(&s, t, &msgs, n)
                        || rec["sha256"] != hash(&rec["request"].to_string())
                    {
                        return Err(format!("bad request or history in {}", path.display()).into());
                    }
                    let lines: Vec<(u64, String)> = serde_json::from_value(rec["sse"].clone())?;
                    let r = stream::parse(&lines)?;
                    let input = r["start_usage"]["input_tokens"]
                        .as_i64()
                        .ok_or("no input count")?;
                    let output = r["usage"]["output_tokens"]
                        .as_i64()
                        .ok_or("no output count")?;
                    if goal > 0 && (goal - input).abs() > 32 {
                        return Err("measured length mismatch".into());
                    }
                    let g = grade(step, &r);
                    let mem: Vec<[u64; 5]> = serde_json::from_value(rec["memory"].clone())?;
                    if mem.len() < 2 || mem.windows(2).any(|w| w[1][0] < w[0][0]) {
                        return Err("missing or unsorted samples".into());
                    }
                    let peak = |k: usize| mem.iter().map(|v| v[k]).max().unwrap();
                    let row = json!({"seq":seq,"task":t["id"],"mode":mode,"turn":i+1,"goal":goal,"expected":step.map(|x|&x["name"]),"input":input,"output":output,"grade":g,"first_ms":r["first_ms"],"text_ms":r["text_ms"],"e2e_ms":r["e2e_ms"],"prefill_tps":r["timings"]["prompt_per_second"],"decode_tps":r["timings"]["predicted_per_second"],"vram_mib":peak(1),"host_mib":peak(3)});
                    if client.is_some() {
                        println!(
                            "{seq:03} {mode} {} {} {input} -> {output} {}",
                            t["id"],
                            i + 1,
                            g["reason"]
                        );
                        rec["response"] = r.clone();
                        rec["row"] = row.clone();
                        write(&path, &rec)?;
                    } else if rec["response"] != r || rec["row"] != row {
                        return Err(format!("result mismatch in {}", path.display()).into());
                    }
                    rows.push(row);
                    if mode == "length" || (mode == "chain" && g["pass"] != true) {
                        break;
                    }
                    if let Some(st) = step {
                        let b = if mode == "chain" {
                            r["content"].clone()
                        } else {
                            reference(st, i)
                        };
                        advance(&mut msgs, &b, st);
                    }
                }
            }
        }
    }
    let totals = |mode: &str, close: bool| {
        let selected: Vec<_> = rows
            .iter()
            .filter(|r| r["mode"] == mode && r["expected"].is_null() == close)
            .collect();
        json!({"n":selected.len(),"pass":selected.iter().filter(|r|r["grade"]["pass"]==true).count(),"named":selected.iter().filter(|r|r["grade"]["named"]==true).count()})
    };
    let summary = json!({"fixed":totals("fixed",false),"fixed_close":totals("fixed",true),"chain_actions":totals("chain",false),"chain_complete":totals("chain",true)["pass"],"length":totals("length",false),"rows":rows});
    Ok(summary)
}
fn review(dir: &Path) -> Res<()> {
    let summary = execute(dir, None)?;
    if summary != read(&dir.join("summary.json"))? {
        return Err("summary mismatch".into());
    }
    println!(
        "Verified {} traces. Fixed {}. Completed {}. Length {}.",
        summary["rows"].as_array().unwrap().len(),
        summary["fixed"],
        summary["chain_complete"],
        summary["length"]
    );
    Ok(())
}
fn main() -> Res<()> {
    let a: Vec<String> = env::args().collect();
    if a.len() == 3 && a[1] == "review" {
        return review(Path::new(&a[2]));
    }
    if a.len() != 6 || a[1] != "run" {
        return Err("run ENGINE GGUF NEW_DIR core|length|long   OR   review DIR".into());
    }
    let profile = &a[5];
    let ctx = match *levels(profile)?.last().unwrap() {
        0 => 8192,
        32768 => 36864,
        _ => 102400,
    };
    let engine = digest(&a[2])?;
    let weight = digest(&a[3])?;
    if engine != ENGINE || !(weight == WEIGHT || weight == FOUR) {
        return Err("not the pinned executable or model".into());
    }
    let dir = Path::new(&a[4]);
    if let Some(p) = dir.parent() {
        fs::create_dir_all(p)?
    }
    fs::create_dir(dir)?;
    let before = monitor::sample();
    let (server, client) = start(&a[2], &a[3], ctx, &dir.join("server.log"))?;
    let warm = json!({"model":"office","stream":true,"temperature":0,"max_tokens":16,"messages":[{"role":"user","content":"仅回复 OK"}]});
    stream::parse(&client.ask(&warm)?)?;
    let args: Vec<String> = OPTS
        .iter()
        .map(|x| {
            if *x == "36864" {
                ctx.to_string()
            } else {
                x.to_string()
            }
        })
        .collect();
    write(
        &dir.join("run.json"),
        &json!({"profile":profile,"suite_sha256":hash(DATA),"engine":engine,"weight":weight,"argv":args,"parallel":1,"api":"POST /v1/messages","api_version":"2023-06-01","warmup":warm,"before":before,"ready":monitor::sample(),"os":env::consts::OS,"time_unix":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs()}),
    )?;
    let summary = execute(dir, Some(&client))?;
    drop(server);
    write(&dir.join("summary.json"), &summary)?;
    review(dir)
}

#[cfg(test)]
mod tests;
