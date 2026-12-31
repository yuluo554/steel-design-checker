# steel-design-checker（Rust 重写版）

[![CI](https://github.com/yuluo554/steel-design-checker/actions/workflows/ci.yml/badge.svg)](https://github.com/yuluo554/steel-design-checker/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-MIT-green)](LICENSE)

![验算台：载入示例卡 → 按门控拒算，逐条列出缺哪条条款](docs/images/rust-gui-verify.png)

> **v0.2.0-rust**：全量 Rust 重写 —— `sdc-core`（知识库/门控/表达式/查表/解析/规则/检查单/docx 报告/基准/套件）+ `sdc-cli`（唯一 CLI 入口 `sdc`）+ `sdc-gui`（`egui/eframe` 原生五页签中文界面）。
> 与旧 Python 实现**逐字节一致**：`harness/diff_harness.py` 92/92 用例 stdout/stderr/退出码全等；24 份 IR、验算书/核查清单/检查单三类 docx 与 legacy 逐字节相同且两次导出稳定（见 [results/](results/)）。
> 旧 Python 实现永久保留在 [`legacy` 分支](https://github.com/yuluo554/steel-design-checker/tree/legacy) 与旧 tag（v0.1.0 / v0.1.1）。

**给结构设计**：5 个连接与稳定验算模块 + 设计说明文本核查（10 条规则）+ GB 55006-2021 符合性
检查单（全 8 章 107 条）+ 内置基准 + docx 交付物。每条结论挂「标准号 + 条号」，全离线、零网络。

**它不是**：自动出图、荷载组合生成、节点构造优化，也不替代正式设计文件与施工图审查。
这句免责声明强制写进每一条计算结果、每份导出的 docx，以及终端输出的最后一行。

## 30 秒跑起来（Rust）

```bash
cargo build --release                       # 需要 Rust 1.85+（eframe 0.32 的 MSRV）
./target/release/sdc selfcheck              # 数据完整性 + 三档 status 看板 + 5 模块门控
./target/release/sdc run --module fillet_weld --case data/examples/A2-fillet-weld.json
./target/release/sdc-gui                    # 原生桌面界面（五页签，中文系统字体）
```

预期：`selfcheck` 打印三档看板（clause 161 / table 13 / formula 14 / rule 10 / checklist 107）
与 5 个模块的 `blocked` 门控；`run` 输出 `结论：blocked（拒算（数据未核对））` 并逐项说明缺哪条核对；
`run` 返回码 `1` 是设计行为（真实数据下拒算、不出数值）。

退出码：`0` 完成 / `1` 降级完成（拒算、有可疑项、指标未达标）/ `2` 输入不可用。

## 命令参考（与旧版同名同参、同文案、同退出码）

| 命令 | 说明 |
|---|---|
| `sdc selfcheck [--json]` | 数据完整性 + status 门控审计 + 推进看板 + 核对队列 |
| `sdc synth [--seed N] [--check]` | 重新生成或校验合成设计说明语料（固定 seed，位级一致） |
| `sdc run --case X.json [--module M] [--json]` | 单模块验算：参数卡 → Result（blocked 时不出数值）；`--module` 校验卡内 module |
| `sdc bench [--cases\|--parse\|--audit\|--sweep\|--all] [--ir-dir DIR] [--workdir DIR] [--markdown] [--json] [--allow-indeterminate]` | 算例通过率 / 解析 F1 / 核查检出率 / 确定性回归 / 一键四基准；`--allow-indeterminate` 只放行「不可判」，未达标/不可用照旧红 |
| `sdc parse --doc X\|--dir DIR [--out F] [--out-dir DIR] [--module M] [--json]` | 文档（.docx/.txt/.md）→ 参数卡 IR（落盘 JSON） |
| `sdc check --ir X.ir.json [--out X.docx] [--json]` | 规则引擎三级判定：IR → 异常/可疑清单（不读文档） |
| `sdc checklist [--ir F] [--answers A.json] [--out X.docx] [--json]` | GB 55006-2021 符合性检查单（全 8 章 107 条） |
| `sdc report --case X.json [--module M] --out X.docx` | 导出 docx 验算书（blocked 也照样出） |
| `sdc gui [--screenshot X.png]` | 启动桌面界面（查找同目录 `sdc-gui`；GUI 已用 egui 重写） |
| `--version` / `-h` / `--help` / `--data-dir DIR` | 版本号 `sdc 0.1.1`（引擎口径版本，跨版本与 legacy 一致）与数据目录解析（显式 > `SDC_DATA_DIR` > 可执行文件同侧 > CWD 上溯） |

> 与 legacy 的差异（仅说明文字，不影响输出）：旧版 `sdc gui` 是进程内启动 PySide6；Rust 版 `sdc gui` 启动同目录 `sdc-gui` 可执行文件（找不到时按输入不可用退出码 2 并给出原因）。文档解析与一键基准在 Rust 版均为**进程内**调用（不再起子进程）。

## 它解决什么问题

规范验算的难点不是套公式，而是**公式与表值的来源可追溯**：一旦强度设计值或 φ 曲线来源不明，
算出来的数值比没有数值更危险。本工具把「条款库」按三档 `status` 管理 —— **只有 `verified` 能进
计算路径**；`located`（条号与主题已定位、数值未核对）与 `pending` 一样让模块 `blocked`，
而且 blocked 结果里**一个数值都没有**，只有逐项缺什么。

数值通路的正确性靠 `fixtures/kb/` 的**合成 verified 夹具**验证（虚构数据、渠道标注"合成夹具"）：
同一套引擎、同一套门控，夹具上出逐步计算，真实数据上拒算。

## 架构

```text
crates/
  organ-core/   共享器官框架（vendored，MIT；确定性 JSON、退出码、Basis/Record/Report/Registry）
  sdc-core/     库：kb（schema/门控/指纹/缓存索引）、expr（白名单 AST 求值）、engine（单位/参数卡/查表/验算）、
                parse（docx/txt 读取、槽位抽取、IR、最小 OOXML zip 写/读）、rules（闸门矩阵/规则引擎）、
                checklist、report（docx 交付物 + 0 外链自检）、selfcheck、bench、suite、synth（splitmix64 语料）、
                commands（CLI 与 GUI 共用的命令层，口径 D08）、paths、util
  sdc-cli/      二进制 sdc（argparse 兼容参数解析、CRLF 文本模式、help 文案逐字节抓自 legacy）
                + examples/inproc_bench（进程内基准驱动）
  sdc-gui/      二进制 sdc-gui（egui/eframe 五页签：验算台 / 设计说明核查 / 规范检查单 / 报告导出 / 知识库与状态）
data/           冻结知识库（43 文件 0.70 MB，sha256 清单见 harness/reference/data_pack.sha256.json）
fixtures/       合成 verified 夹具（kb/ 数值通路、rules_kb/ 规则异常通路）
harness/        差分与基准（diff_harness.py / bench_harness.py / check_artifacts.py / prepare_diff.py / cases/）
results/        实测报告（diff-sdc.* / bench-sdc.* / artifacts-compare.json）
tools/          check_data_sha256.py（数据包冻结守门）
```

- 依赖：`flate2` / `sha2` / `encoding_rs` / `regex` / `fancy-regex`（核心）；`eframe` / `egui` / `png`（仅 GUI）。无运行期网络。
- 确定性 JSON 复用 `organ-core`（复刻 Python `json.dumps(ensure_ascii=False, indent=2, sort_keys=True)`）；排序写出走借用实现，不深拷贝。
- 进程内缓存：`load_kb_cached` 按（路径 + 文件元数据签名）缓存已校验知识库；`corpus_payloads` 缓存固定 seed 语料；`KB.fingerprint()` 缓存数据指纹。模块门控与 `bench --all` 的两遍解析在进程内并行执行（每份文件字节与串行结果一致）。
- 注意：`plan/`、`DEVELOPMENT.md`、`docs/技术报告.*` 为旧 Python 阶段的设计与决策记录，原样保留作台账；实现以本 README 与 `crates/` 为准。

## 行为等价与差分验证

```bash
cargo test --workspace                                   # Rust 侧协议/行为测试（141 条）
cargo clippy --workspace --all-targets -- -D warnings    # 零告警
cargo fmt --all -- --check
python harness/prepare_diff.py                           # 取 legacy 分支为 oracle，种 .work/ 并生成 24 份 IR
python harness/diff_harness.py --config harness/cases/sdc.json \
  --json results/diff-sdc.json --md results/diff-sdc.md  # 92 用例：stdout/stderr/退出码逐字节
python harness/check_artifacts.py --json results/artifacts-compare.json  # 24 IR + 3 类 docx 字节对比
python tools/check_data_sha256.py --legacy-src .work/oracle/sdc            # 数据包 43 文件 sha256 对撞
```

实测结果（2026-12-31，本机 Windows 11 / Python 3.14.5 / Rust 1.95.0）：

| 检查 | 结果 |
|---|---|
| `diff_harness`（92 用例：help/版本/参数错误/selfcheck/run/bench 全模式/parse/check/checklist/report/synth/夹具数值/单位变体/错误路径） | **92 pass / 0 fail / 0 error** |
| 产物字节（24 份 IR + 验算书 7329 B + 核查清单 7491 B + 检查单 28587 B） | **ALL MATCH**（与 legacy 逐字节一致；Rust 两次导出逐字节一致；0 外链） |
| 数据包冻结 | **43 文件 sha256 与 legacy 分支一致**（`harness/reference/data_pack.sha256.json`） |
| docx 交付物自检 | 0 外链（部件白名单/关系目标/正文 URL 与盘符路径扫描）、creator/lastModifiedBy=`REPORT_PLACEHOLDER`、Application=`sdc-report`、免责声明必存、无时间戳 |

## 基准（cold / inproc）

```bash
cargo build --release --all-targets
python harness/bench_harness.py --config harness/cases/sdc-bench.json \
  --json results/bench-sdc.json --md results/bench-sdc.md
```

口径与 Phase-1 盘点一致：**cold** 每次新进程（Windows 进程创建地板 min 9.6 / 中位 18.1 ms）；
**inproc** 进程内循环调用（Python `main(argv)` 重定向 stdout；Rust `sdc_cli::run_captured` 写入内存 sink，含完整参数解析与 KB 加载/缓存路径）；
倍数 = Python 中位 / Rust 中位，同机同输入。完整 JSON 见 [results/bench-sdc.json](results/bench-sdc.json)，Markdown 见 [results/bench-sdc.md](results/bench-sdc.md)。

**cold / inproc（CLI 全链路）**

| 用例 | Python cold 中位 ms | Rust cold 中位 ms | cold × | Python inproc 中位 ms | Rust inproc 中位 ms | inproc × | Python 峰值 MB | Rust 峰值 MB |
|---|---|---|---|---|---|---|---|---|
| `selfcheck --json` | 177.089 | 31.334 | 5.65 | 19.578 | 1.933 | **10.13** | 27.39 | 9.43 |
| `run A2`（真实数据 blocked 文本） | 172.004 | 30.814 | 5.58 | 13.711 | 0.823 | **16.67** | 27.17 | 9.14 |
| `run A5`（真实数据 blocked json） | 174.190 | 30.660 | 5.68 | 14.826 | 0.882 | **16.82** | 27.03 | 9.21 |
| `run A2`（verified 夹具，出数值） | 168.941 | 24.594 | 6.87 | 3.940 | 0.775 | 5.09 | 24.82 | 5.64 |
| `run A5`（verified 夹具，出数值） | 163.853 | 24.208 | 6.77 | 3.919 | 0.634 | 6.18 | 24.54 | 5.63 |
| `parse` 单 docx → IR | 164.677 | 27.942 | 5.89 | 2.083 | 0.738 | 2.82 | 24.64 | 7.53 |
| `bench --parse`（24 IR） | 155.091 | 28.946 | 5.36 | 5.477 | 2.230 | 2.46 | 24.58 | 5.91 |
| `bench --audit`（24 IR） | 293.203 | 36.361 | 8.06 | 138.406 | 4.842 | 28.59 | 27.53 | 9.22 |
| **`bench --all --markdown`** | 1850.916 | 95.773 | 19.33 | **2117.116** | **25.927** | **81.66** | 29.29 | 26.23 |
| **`bench --sweep`** | 1709.841 | 98.718 | 17.32 | **1989.364** | **26.237** | **75.82** | 29.14 | 26.55 |

> 与 Phase-1 基线（`baselines/archived_inproc.json`：`bench_all` 1220.958 ms、`bench_sweep` 1298.736 ms、`run_fillet` 14.657 ms、`selfcheck` 18.955 ms）对照：`bench --all` 1220.958 / 25.927 = **47.1×**，`run` 14.657 / 0.823 = **17.8×**，`selfcheck` 18.955 / 1.933 = **9.8×**。两个 legacy 基线差异来自本次同机复测时系统负载（legacy 本次 2117 ms vs 前次 1221 ms），本表采用同次配对实测（harness 同进程轮内先 Python 后 Rust）。

**包体与 GUI（Windows x64，`cargo build --release` 后）**

| 项 | legacy（Release zip / 源码态） | Rust 实测 | 倍数 |
|---|---|---|---|
| GUI 分发包 `sdc-gui-windows-x64.zip` | 44.05 MB（PyInstaller + CPython + PySide6） | **3.26 MB**（exe 6.85 MB 压缩） | **13.5×** |
| CLI 分发包 `sdc-cli-windows-x64.zip` | 5.87 MB | **1.45 MB**（exe 3.22 MB 压缩） | **4.0×** |
| GUI 启动（到首帧，native 桌面；5 次中位） | 0.342 s（offscreen 源码态总启动，无渲染） | **0.329 s** 首帧 / 0.716 s 进程总时长 | ≈1×（**未达 2–5×**） |
| GUI 峰值内存（首帧退出，psapi PeakWorkingSet） | ~26–29 MB（CLI 口径） | **108.9 MB** | 0.25×（更高） |
| 单进程 CLI 峰值 WS | 27.0–29.3 MB | 5.6–9.4 MB（`bench --all` 26.2 MB） | 3–5× |

**GUI 说明（如实）**：`sdc-gui` 为 egui/eframe（glow 后端）原生窗口，启动时从系统读取中文字体
（优先 `C:/Windows/Fonts/msyh.ttc`，回退 simhei/simsun/Deng/Noto/wqy/PingFang；本机实测加载 msyh.ttc）、
创建 GL 上下文并构建五页签 + 刷新 selfcheck 看板。首帧 329 ms 与 legacy offscreen 0.342 s 基本持平，
**未达到 plan 预估的 0.03–0.08 s**：瓶颈是 GL 上下文初始化与 19.7 MB 系统 TTC 字体解析（以及首次
selfcheck 看板构建），不是业务逻辑；峰值内存 109 MB 也高于 legacy 的 26–29 MB（GL 驱动 + 字体）。
包体 3.26 MB 显著优于 legacy 44 MB。GUI 自动验收（`--autotest`）：五页签切换 + 验算台载入示例卡
（结论 blocked，退出码 1）+ 核查（abnormal，退出码 1）+ 检查单（107 条覆盖 8 章）+ 导出三类 docx
（0 外链、占位符元数据、免责声明在正文、验算书重复导出逐字节一致）+ 一键基准（7 达标 / 2 不可判），
截图见 `shots/`（任务目录）与 [docs/images/rust-gui-verify.png](docs/images/rust-gui-verify.png)。

### 「100×」口径：哪些达到、哪些没有

| 指标 | 目标 | 实测 | 判定 |
|---|---|---|---|
| `bench --all` 进程内 | 40–100×（架构收益） | **47×（对 Phase-1 基线）/ 82×（同次配对）** | **落在 40–100× 区间，未到 100×**。架构收益成立：legacy 每次 `--all` 为两遍解析各起子进程并重载 KB；Rust 同进程并行解析 + 缓存 KB。剩余 ~26 ms 主要是 24 份 docx 磁盘读取与 24 份 IR JSON 序列化/落盘的 I/O，已接近 I/O 地板 |
| `run` 单模块 / `selfcheck` / `bench --audit` 进程内 | 15–30× | 16.7–16.8× / 10.1× / 28.6× | 部分达到；`selfcheck` 受渲染与全量看板构建限制为 ~10× |
| CLI 冷启动 | 8–15×（受 spawn floor 封顶） | 5.4–8.1×（Rust 24–36 ms，含 KB 读取；Rust 极小二进制地板 18 ms） | **未达 8–15×**，受进程创建 + KB 读取限制 |
| GUI 安装包 | 10–15 MB（3–4×） | 3.26 MB（13.5×） | **超出预期** |
| CLI 安装包 | ~1.5 MB（4×） | 1.45 MB（4.0×） | 达到 |
| GUI 启动 | ≤0.1 s（2–5×） | 0.329 s 首帧 | **未达**（见上） |
| `bench --parse` / `parse` 单文档 进程内 | — | 0.4–2.8× | **低于 legacy**（legacy 在该口径下因子进程/模块缓存不同而更快或持平；Rust 每次真实读取文件并重新解析/序列化） |

**结论：本仓整体不承诺 100×**；唯一接近 100× 的是 `bench --all` 进程内（47–82×，取决于基线取 Phase-1 还是同次配对），其余指标如实为 1–29× 或未达预期（GUI 启动/内存）。

## GUI（`sdc-gui`）

- 五页签：① 验算台（5 模块表单 + 示例卡/文件载入 + steps/basis/blocked 表 + 与 `sdc run` 同源的结果原文）；
  ② 设计说明核查（`parse` + `check`，与终端同一批行）；③ 规范检查单（107 条 + 人工答复列 + 按答复重判）；
  ④ 报告导出（验算书/核查清单/检查单 docx + 落盘前 0 外链与免责声明自检）；⑤ 知识库与状态（selfcheck 看板 + 一键基准）。
- 界面与 CLI 共用 `sdc_core::commands`（口径 D08）：同一批异常映射、同一退出码、同一份文本渲染器。
- 不依赖外网；中文从系统字体读取（不内嵌字体以控制包体），找不到任何系统 CJK 字体时回退 egui 默认字体并仍可运行。
- 便捷参数（仅用于验收/测量）：`--data-dir DIR`、`--screenshot X.png`（首帧截图后退出）、
  `--probe-json F`（写首帧/字体信息）、`--exit-after-first-frame`、`--autotest OUT.json --shot-dir DIR --export-dir DIR`（驱动五页签并输出 JSON）。

## 迁移说明（从 Python 版迁到 Rust 版）

| 旧入口 | 新入口 |
|---|---|
| `python -m sdc <cmd> ...`（`PYTHONPATH=src`） | `sdc <cmd> ...`（同参数、同文案、同退出码；`sdc --version` 仍为 `sdc 0.1.1`） |
| `sdc-cli.exe`（PyInstaller） | `sdc.exe`（单二进制，3.2 MB） |
| `sdc-gui.exe`（PySide6） | `sdc-gui.exe`（egui/eframe，6.8 MB；`sdc gui` 会找同目录 `sdc-gui.exe`） |
| Python 库 API（`sdc.engine` / `sdc.kb` / `sdc.parse` / `sdc.rules` / `sdc.report` / `sdc.suite` / `sdc.synth`） | Rust 库 `sdc_core::*`（同名模块：`kb` `engine` `expr` `parse` `rules` `checklist` `report` `selfcheck` `bench` `suite` `synth` `commands` `paths` `util`） |
| `tests/fixtures/` | `fixtures/`（知识库夹具与规则夹具原样保留） |

旧 Python 实现不再存在于 `main`：`src/` `tests/` `scripts/` `pyproject.toml` `sdc.spec` 已移除，完整历史与可运行源码在 `legacy` 分支与 tag `v0.1.1`。

## 已知限制（如实登记）

- **真实数据下五个模块全部 `blocked`**：条款库 161 条里只有 5 条 `verified`，强度设计值 f 与焊缝/螺栓表值仍 `located`；真实参数卡上不出数值，这是设计行为。
- **算例通过率分母为 0**：`data/cases/` 为空，`bench` 显式输出「分母 0，样本待补」，不虚报达标；`--allow-indeterminate` 只把「不可判」从 exit 1 摘出，指标表仍写「不可判」。
- **10 条核查规则依据全部 `located`**：可硬判 `abnormal` 的规则分母为 0（仅 `consistency` 在 located 档可判 abnormal，夹具 `fixtures/rules_kb` 上验证了 verified 档 abnormal 通路）。
- **GUI 启动/内存未达 plan 预期**（见上）；无文件选择对话框（egui 默认特性未启用系统文件对话框），路径通过文本框输入；鼠标点击级交互未做自动化，只做了 `--autotest` 的程序化驱动（五页签切换、验算、核查、检查单、导出、基准）。
- `bench --parse` / `bench --audit` 进程内倍数低于 1（0.4×/0.2× 量级，见上表），原因是 legacy 的该命令只读 24 个已落盘 IR 并复用 Python 模块缓存，而 Rust 每次启动进程都重新读取/解析 IR 文件；Rust 冷启动仍快 5.4×。
- **可选 extras 只剩 Rust crate 依赖**；旧 `dev/gui/pkg` extras 随 Python 版留在 `legacy`。
- 导出的 docx 走「0 外链」硬门，不含任何 URL；需要出处请读仓库条款库。

## 版权与免责

条款库只登记条号与要点，不转载规范正文；导出物不写渠道 URL、不写绝对路径。
计算结论来自仓库里的公式与规则表，**不引入 LLM、不联网**，任何结论都能回溯到
「哪一条款、哪一式、哪个表值」——也包括回溯到它错在哪。

> 辅助验算工具，不替代正式设计文件与施工图审查。
