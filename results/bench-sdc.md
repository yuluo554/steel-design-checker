# Benchmark report: steel-design-checker

三口径：cold（新进程）/ inproc（进程内单次调用）/ pure（仅器官计算）。倍数列 = python 中位 / rust 中位。

## cold & inproc

| case | python cold med ms | rust cold med ms | cold × | python inproc med ms | rust inproc med ms | inproc × | py peak MB | rs peak MB |
|---|---|---|---|---|---|---|---|---|
| selfcheck --json | 177.089 | 31.334 | 5.65 | 19.5784 | 1.9327 | 10.13 | 27.39 | 9.43 |
| run A2 fillet-weld (repo data, blocked) | 172.004 | 30.814 | 5.58 | 13.7112 | 0.8225 | 16.67 | 27.17 | 9.14 |
| run A5 column-buckling (repo data, blocked) | 174.19 | 30.66 | 5.68 | 14.8264 | 0.8815 | 16.82 | 27.03 | 9.21 |
| run A2 fillet-weld (verified fixture, numeric ratio) | 168.941 | 24.594 | 6.87 | 3.9395 | 0.7747 | 5.09 | 24.82 | 5.64 |
| run A5 column-buckling (verified fixture, numeric ratio) | 163.853 | 24.208 | 6.77 | 3.9193 | 0.6337 | 6.18 | 24.54 | 5.63 |
| parse single docx -> IR | 164.677 | 27.942 | 5.89 | 2.0829 | 0.738 | 2.82 | 24.64 | 7.53 |
| bench --parse (24 IR) | 155.091 | 28.946 | 5.36 | 5.4774 | 2.2298 | 2.46 | 24.58 | 5.91 |
| bench --audit (24 IR) | 293.203 | 36.361 | 8.06 | 138.406 | 4.8418 | 28.59 | 27.53 | 9.22 |
| bench --all --markdown | 1850.916 | 95.773 | 19.33 | 2117.1159 | 25.9272 | 81.66 | 29.29 | 26.23 |
| bench --sweep | 1709.841 | 98.718 | 17.32 | 1989.3639 | 26.2374 | 75.82 | 29.14 | 26.55 |

## spawn floor (Windows process creation)

| process | n | min ms | median ms | peak WS MB |
|---|---|---|---|---|
| python_noop | 20 | 27.47 | 33.45 | 12.05 |
| python_import_json | 20 | 46.58 | 62.26 | 16.55 |
| node_noop | 20 | 71.6 | 81.68 | 33.9 |
| rust_list | 30 | 9.6 | 18.09 | 4.86 |
| cmd_noop | 20 | 16.34 | 19.03 | 5.41 |

## notes

- 冷启动口径：每次新进程（subprocess.Popen），1 次预热 + n 次，取 min/median/max，PeakWorkingSet 由 psapi.GetProcessMemoryInfo 取得（沿用 baselines/measure.py）。
- 进程内口径：Python 导入 CLI 模块后循环调用 main(argv)、stdout 重定向到 devnull；Rust 循环调用进程内入口写入内存 sink（不含进程创建）；n 次取中位（沿用 baselines/inproc_rules.py）。
- 纯计算口径：只调用 pack.evaluate(subject, basis)，输入 JSON 预先读入；Python/Rust 各自 n 次取中位（沿用 baselines/inproc_pure.py）。
- 倍数列 = python 中位耗时 / rust 中位耗时（>1 表示 Rust 更快）。
- Windows 进程创建地板（harness/reference/spawn_floors.json，Phase-1 实测）：Rust 极小二进制冷启动 min 9.60 / 中位 18.09 ms（峰值 WS 4.86 MB）；python -c pass min 27.47 / 中位 33.45 ms；python -c 'import json,argparse,hashlib,re,unicodedata' min 46.58 / 中位 62.26 ms；cmd /c echo min 16.34 / 中位 19.03 ms。因此 CLI 冷启动端到端最多约 8–15×（Python→Rust），不能把解释器启动包装成算法 100×。
