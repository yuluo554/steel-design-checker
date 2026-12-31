# Golden fixtures（由 harness/gen_golden.py 生成，勿手改）

| 子目录 | 内容 | 来源 |
|---|---|---|
| `edge/*.json` + `*.expected` | 6 组边界对象；输入 -> `json.dumps(ensure_ascii=False, indent=2)` | CPython 3.14.5 |
| `floats/corpus.tsv` | 4,357 行 `bits<TAB>repr` | 随机（seed 20261231）+ 边界 f64，`json.dumps(float)` |
| `parse_errors.json` | 61 条畸形 JSON + `str(JSONDecodeError)` | CPython 3.14.5 `json.loads` |
| `byteproof/*.json` | 15 器官 `check --json` 真实 stdout + `_list.json` | `repos/byteproof` 只读克隆 |
| `speccalc/*.json` | `_list.json` + 17 个 steel-member `check --json` 真实 stdout | `repos/speccalc` + 冒烟样例 |
| `clauseproof/*.json` | 6 器官 `check --json` 真实 stdout | `repos/clauseproof` 只读克隆 |
| `manifest.json` | 每个文件的字节数、sha256、生成命令、legacy 退出码 | 生成器写入 |

仓内 stdout 已把 CRLF 归一为 LF（Windows 下 Python 文本模式会输出 CRLF；CLI 层的 CRLF 翻译由 `organ_core::cli::crlf_translate` 负责，不在 JSON 写出器里）。

重建：`python harness/gen_golden.py`（只读 legacy clone，不写回）。
