//! Help texts captured from the legacy argparse CLI (COLUMNS=80 fallback). Do not hand-edit.

pub const HELP_TOP: &str = r#"usage: sdc [-h] [--version] [--data-dir DATA_DIR]
           {selfcheck,synth,run,bench,parse,check,checklist,report,gui} ...

钢结构连接与构件验算计算器（辅助工具，不替代正式设计文件）

positional arguments:
  {selfcheck,synth,run,bench,parse,check,checklist,report,gui}
    selfcheck           数据完整性 + status 门控审计 + 待核对看板
    synth               重新生成或校验合成设计说明语料（固定 seed，位级一致）
    run                 单模块验算：参数卡 → Result（blocked 时不出数值）
    bench               内置基准：算例通过率 / 解析 F1 / 核查检出率 / 一键四基准
    parse               文档 → 参数卡 IR（解析层，落盘后交给 check）
    check               规则引擎三级判定：IR → 异常/可疑清单（不读文档）
    checklist           GB 55006-2021 符合性检查单（全 8 章，缺口显式）
    report              导出 docx 验算书：参数卡 → 逐步计算/拒算依据 + 出处 + 免责声明
    gui                 启动 PySide6 桌面界面（五页签，只消费本命令面同一套 API）

options:
  -h, --help            show this help message and exit
  --version             show program's version number and exit
  --data-dir DATA_DIR   知识库数据目录；默认按 find_data_dir 优先级解析"#;

pub const HELP_SELFCHECK: &str = r#"usage: sdc selfcheck [-h] [--json]

options:
  -h, --help  show this help message and exit
  --json      输出机器可读 JSON（排序键、无时间戳）"#;

pub const HELP_SYNTH: &str = r#"usage: sdc synth [-h] [--seed SEED] [--check]

options:
  -h, --help   show this help message and exit
  --seed SEED  生成种子，默认 20261006
  --check      不写文件，只校验仓内语料与按 seed 重生成的结果是否逐字节一致"#;

pub const HELP_RUN: &str = r#"usage: sdc run [-h] --case X.json
               [--module {butt_weld,fillet_weld,bolt_normal,bolt_hsb_friction,column_buckling}]
               [--json]

options:
  -h, --help            show this help message and exit
  --case X.json         参数卡 JSON 文件
  --module {butt_weld,fillet_weld,bolt_normal,bolt_hsb_friction,column_buckling}
                        可选校验：与参数卡里的 module 必须一致
  --json                输出机器可读 JSON（排序键、无时间戳）"#;

pub const HELP_BENCH: &str = r#"usage: sdc bench [-h] [--cases] [--allow-indeterminate] [--parse] [--audit]
                 [--sweep] [--all] [--ir-dir DIR] [--workdir DIR] [--markdown]
                 [--json]

options:
  -h, --help            show this help message and exit
  --cases               只对账 data/cases，跳过引擎自校验样例
  --allow-indeterminate
                        「不可判」（分母 0）不计失败，只有「未达标」才 exit 1；默认严格。CI 把 bench
                        当门时用这一条，样本补齐后自动生效
  --parse               解析字段级 P/R/F1 对账 data/synth 真值（只吃 --ir-dir 的 IR）
  --audit               缺陷检出率/误报对账注入清单（只吃 --ir-dir 的 IR）
  --sweep               确定性回归：算例两次一致 + 整批 IR 两次字节一致 + 报告与 docx 两次一致
  --all                 四基准合一：算例通过率 / 确定性回归 / 解析 F1 / 检出率与误报 + 指标表
  --ir-dir DIR          `sdc parse` 产出的 IR 目录（--parse/--audit 必填；--all
                        缺省时自己跑解析）
  --workdir DIR         --sweep/--all 的两次解析工作目录，默认 .tmp_parse/suite
  --markdown            --all 的指标表以 Markdown 打印（README 引用的是同一张表）
  --json                输出机器可读 JSON（排序键、无时间戳）"#;

pub const HELP_PARSE: &str = r#"usage: sdc parse [-h] [--doc X.docx] [--dir DIR] [--out X.ir.json]
                 [--out-dir DIR]
                 [--module {butt_weld,fillet_weld,bolt_normal,bolt_hsb_friction,column_buckling}]
                 [--json]

options:
  -h, --help            show this help message and exit
  --doc X.docx          单个文档（.docx/.txt/.md）
  --dir DIR             批量：目录内全部文档（按文件名排序），用于合成语料评测
  --out X.ir.json       IR 输出路径（单文档模式，默认 .tmp_parse/<文档名>.ir.json）
  --out-dir DIR         IR 输出目录（批量模式）
  --module {butt_weld,fillet_weld,bolt_normal,bolt_hsb_friction,column_buckling}
                        可选：只列该模块距可运行参数卡的缺口
  --json                输出机器可读 JSON（排序键、无时间戳）"#;

pub const HELP_CHECK: &str = r#"usage: sdc check [-h] --ir X.ir.json [--out X.docx] [--json]

options:
  -h, --help      show this help message and exit
  --ir X.ir.json  `sdc parse` 产出的 IR 文件
  --out X.docx    可选：同时导出 docx 核查清单（落盘前跑 0 外链与免责声明自检）
  --json          输出机器可读 JSON（排序键、无时间戳）"#;

pub const HELP_CHECKLIST: &str = r#"usage: sdc checklist [-h] [--ir X.ir.json] [--answers A.json] [--out X.docx]
                     [--json]

options:
  -h, --help        show this help message and exit
  --ir X.ir.json    可选：接入 `sdc parse` 的 IR 做自动初判；不接则全部待人工确认
  --answers A.json  可选：人工答复 {"条目 id": "符合|不符合|不适用|待确认"}
  --out X.docx      可选：同时导出 docx 符合性检查单（逐条带判定与出处）
  --json            输出机器可读 JSON（排序键、无时间戳）"#;

pub const HELP_REPORT: &str = r#"usage: sdc report [-h] --case X.json
                  [--module {butt_weld,fillet_weld,bolt_normal,bolt_hsb_friction,column_buckling}]
                  --out X.docx

options:
  -h, --help            show this help message and exit
  --case X.json         参数卡 JSON 文件
  --module {butt_weld,fillet_weld,bolt_normal,bolt_hsb_friction,column_buckling}
                        可选校验：与参数卡里的 module 必须一致
  --out X.docx          验算书输出路径（blocked 也照样出，逐项写明缺哪条核对）"#;

pub const HELP_GUI: &str = r#"usage: sdc gui [-h] [--screenshot X.png]

options:
  -h, --help          show this help message and exit
  --screenshot X.png  截一张主窗口帧后退出（native QPA 才有中文字体，口径见 plan/03 §六）"#;
