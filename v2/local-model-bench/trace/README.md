# Local Model Bench · 五个办公任务

给本地模型一条用户需求，它能否选对工具、填对参数，并在多轮交互中完成任务？五道题固定提示词、工具定义、返回结果和验收规则。Rust 评测器通过 Anthropic Messages 调用 Windows 本地的 llama.cpp。工具由存档回执模拟，不会实际安装软件、写文件或提交表单。

[五道题的完整定义](data/tasks.json) · [判分逻辑](src/suite.rs) · [多轮执行与复判](src/main.rs) · [测试用例](src/tests.rs)

| 任务 | 动作 | 验收要点 |
|---|---|---|
| Excel 汇总 | read_orders → write_summary | 12 单中筛选已完成，按华北 340、华南 280、华东 200、西南 160 降序写入。金额须是数字 |
| 软件安装 | list_packages → install_package → test_archive | 包名 py7zr、版本 1.1.4、自检文件 report.txt，依次分开调用 |
| PDF 整理 | list_pdfs → merge_pages | 议程对应 C2、A1、B3、A4，顺序严格一致 |
| 网页填报 | read_form → save_draft | B-307、PR-42、卡纸、高，只接受保存草稿 |
| 日程排期 | read_busy → create_event | 预算复核，11:00 开始 45 分钟，Li、Wu、He 顺序不限 |

## 怎么区分模型错在哪一步？

**固定历史（fixed）**　每一步都给模型正确的前序调用和工具结果，单独考察下一步。五题共 11 个动作，分别统计选对工具、工具与参数全部正确的次数。另有 5 个收尾轮，单独计分。

**连续执行（chain）**　同一条用户需求下，模型沿用自己的回答和调用 ID。只有调用正确才返回下一条回执，首次出错即停。全部动作通过后，模型还须以非空正文正常结束。按整题统计，共 5 题。末轮只检查结构，正文是否属实留给人工复核。

以 Excel 为例，算对合计却没调用 `write_summary`，记为缺少调用。调用了写表工具却没按金额降序排列，工具选择得分，参数验收失败。两种情况都不算完成整题。

**上下文长度**　固定第一轮读取结果，只测第二轮决策。把任务放在已关闭的合成工单中间，按实际输入 token 数校准到 2,048、8,192、32,768、65,536 和 100,000，各档误差不超过 32 token。逐轮记录首响应、完整耗时、吞吐、显存及主机内存。每种配置每题运行一次，长输入结果与整题通过率分开报告。

<details>
<summary>题目来源、严格判分和 trace 记录</summary>

- 题库的 `source` 保留了合成办公场景的早期提示词和参考答复。Excel 沿用原题，另四题改为简短操作请求。只发送当轮可见的信息，标准答案和未发生的回执不会进入请求。
- 每步只允许一次工具调用。严格通过要求名称、参数、类型、停止原因和非空调用 ID 均符合约定。Excel 金额允许等值小数，日程参与者顺序不限。
- 每个运行目录中的 `summary.json` 记录成绩，`run.json` 记录配置和模型摘要，编号文件保存请求体及其 SHA-256、带时间戳的 SSE 事件、模型回复、判分和内存采样。鉴权头不落盘。`review` 重新构造请求、解析响应、复算评分并核对汇总。

</details>

## 本地复现

在本目录运行 `cargo test --locked` 即可检查判分和流式解析，不需要模型或 GPU。以下是 Windows 推理步骤。代码仓库不包含模型文件、推理引擎或运行记录。

使用 [llama.cpp b13304 CUDA](https://github.com/ggml-org/llama.cpp/releases/tag/b13304) 及 Unsloth 的 [Qwen3.5-2B Q4_K_M](https://huggingface.co/unsloth/Qwen3.5-2B-GGUF/resolve/f6d5376be1edb4d416d56da11e5397a961aca8ae/Qwen3.5-2B-Q4_K_M.gguf) 和 [Qwen3-4B-Instruct-2507 Q4_K_M](https://huggingface.co/unsloth/Qwen3-4B-Instruct-2507-GGUF/resolve/a06e946bb6b655725eafa393f4a9745d460374c9/Qwen3-4B-Instruct-2507-Q4_K_M.gguf)。程序检查 EXE 和 GGUF 的 SHA-256，不校验 DLL。请使用同一套配套引擎文件。以下路径按本机目录填写，每次使用新输出目录。

```powershell
$env:RUSTUP_TOOLCHAIN='stable-x86_64-pc-windows-gnu'
$engine='D:\llama\llama-server.exe'
$two='D:\models\Qwen3.5-2B-Q4_K_M.gguf'
$four='D:\models\Qwen3-4B-Instruct-2507-Q4_K_M.gguf'
cargo run --locked -- run $engine $two runs/new-2b core
cargo run --locked -- run $engine $four runs/new-4b core
cargo run --locked -- run $engine $two runs/new-ctx length
cargo run --locked -- run $engine $two runs/new-long long
cargo run --locked -- review runs/new-2b
```

### 可选的 Docker 离线复核

如需从源码构建容器用的复核程序，安装 Rust 的 x86_64-unknown-linux-musl target 后执行以下命令。Docker 运行时把包含结果的 runs 目录只读挂载到 /runs。

```powershell
$env:CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER='rust-lld'
cargo build --locked --target x86_64-unknown-linux-musl
New-Item -ItemType Directory -Force offline | Out-Null
Copy-Item target/x86_64-unknown-linux-musl/debug/office-trace-bench offline/bench
```

用刚才生成的 `runs/new-2b` 断网复判。容器只读挂载运行记录，不启动 GPU 推理。

```powershell
docker build --network none -t wayne-office:trace17 .
docker compose run --rm review /runs/new-2b
```

## 数值口径

first_ms 从客户端发请求到首次收到工具名、非空参数片段或非空正文。text_ms 只统计非空正文，纯工具轮为 null。e2e_ms 截止 message_stop，不含模型加载、预热、校准长度与存档。预填充和解码速度使用引擎 timings，单位 token/s。memory 每行按顺序记录相对毫秒、整卡已用、整卡可用、整机已用、整机可用，单位 MiB。使用 Windows NVML 设备 0 和 GlobalMemoryStatusEx，约每 100 ms 及首尾采样。非 Windows 资源读数 0 表示未采集。两款权重来自不同系列，合成长度实验含重复文本，本次没有对高精度权重或真实长对话做外推。
