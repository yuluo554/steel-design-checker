# Differential report: steel-design-checker

- cases: **92** · pass: **92** · fail: **0** · error: **0**

| case | python rc | rust rc | py stdout B | rs stdout B | result |
|---|---|---|---|---|---|
| help top | 0 | 0 | 1402 | 1402 | PASS |
| version | 0 | 0 | 11 | 11 | PASS |
| no args | 2 | 2 | 1402 | 1402 | PASS |
| bogus cmd | 2 | 2 | 0 | 0 | PASS |
| sub help selfcheck | 0 | 0 | 164 | 164 | PASS |
| sub help synth | 0 | 0 | 258 | 258 | PASS |
| sub help run | 0 | 0 | 513 | 513 | PASS |
| sub help bench | 0 | 0 | 1417 | 1417 | PASS |
| sub help parse | 0 | 0 | 864 | 864 | PASS |
| sub help check | 0 | 0 | 356 | 356 | PASS |
| sub help checklist | 0 | 0 | 548 | 548 | PASS |
| sub help report | 0 | 0 | 550 | 550 | PASS |
| sub help gui | 0 | 0 | 224 | 224 | PASS |
| run missing --case | 2 | 2 | 0 | 0 | PASS |
| run bad option | 2 | 2 | 0 | 0 | PASS |
| run bad module choice | 2 | 2 | 0 | 0 | PASS |
| selfcheck text | 0 | 0 | 11030 | 11030 | PASS |
| selfcheck json | 0 | 0 | 104427 | 104427 | PASS |
| run A2 text | 1 | 1 | 1790 | 1790 | PASS |
| run A2 json | 1 | 1 | 2064 | 2064 | PASS |
| run A5 text | 1 | 1 | 1376 | 1376 | PASS |
| run A5 json | 1 | 1 | 1436 | 1436 | PASS |
| run module mismatch | 2 | 2 | 0 | 0 | PASS |
| run missing file | 2 | 2 | 0 | 0 | PASS |
| synth check | 0 | 0 | 48 | 48 | PASS |
| bench cases | 1 | 1 | 778 | 778 | PASS |
| bench cases json | 1 | 1 | 480 | 480 | PASS |
| bench allow | 0 | 0 | 900 | 900 | PASS |
| bench allow json | 0 | 0 | 478 | 478 | PASS |
| bench multi | 2 | 2 | 0 | 0 | PASS |
| bench parse no ir-dir | 2 | 2 | 0 | 0 | PASS |
| bench parse allow | 2 | 2 | 0 | 0 | PASS |
| bench cases workdir | 2 | 2 | 0 | 0 | PASS |
| bench sweep ir-dir | 2 | 2 | 0 | 0 | PASS |
| parse no args | 2 | 2 | 0 | 0 | PASS |
| parse both | 2 | 2 | 0 | 0 | PASS |
| parse missing dir | 2 | 2 | 0 | 0 | PASS |
| parse single docx text | 0 | 0 | 1217 | 1217 | PASS |
| parse single docx json | 0 | 0 | 4008 | 4008 | PASS |
| parse single txt | 0 | 0 | 1029 | 1029 | PASS |
| parse single module | 0 | 0 | 565 | 565 | PASS |
| parse bad format | 0 | 0 | 982 | 982 | PASS |
| parse batch | 0 | 0 | 2256 | 2256 | PASS |
| check missing ir | 2 | 2 | 0 | 0 | PASS |
| check 0013 text | 1 | 1 | 2015 | 2015 | PASS |
| check 0013 json | 1 | 1 | 2601 | 2601 | PASS |
| check 0000 text | 0 | 0 | 1043 | 1043 | PASS |
| check 0000 json | 0 | 0 | 1320 | 1320 | PASS |
| check --out | 1 | 1 | 2054 | 2054 | PASS |
| checklist no ir | 1 | 1 | 17270 | 17270 | PASS |
| checklist no ir json | 1 | 1 | 111671 | 111671 | PASS |
| checklist with ir | 0 | 0 | 17322 | 17322 | PASS |
| checklist with ir json | 0 | 0 | 111449 | 111449 | PASS |
| checklist answers | 0 | 0 | 17526 | 17526 | PASS |
| checklist --out | 0 | 0 | 17365 | 17365 | PASS |
| report missing out | 2 | 2 | 0 | 0 | PASS |
| report A2 | 1 | 1 | 151 | 151 | PASS |
| report A5 | 1 | 1 | 151 | 151 | PASS |
| data dir nonexistent | 2 | 2 | 0 | 0 | PASS |
| untracked option before cmd | 2 | 2 | 0 | 0 | PASS |
| data-dir missing value | 2 | 2 | 0 | 0 | PASS |
| fixture run butt_weld json | 0 | 0 | 1820 | 1820 | PASS |
| fixture run butt_weld text | 0 | 0 | 1250 | 1250 | PASS |
| fixture run fillet_weld json | 0 | 0 | 2558 | 2558 | PASS |
| fixture run fillet_weld text | 0 | 0 | 1551 | 1551 | PASS |
| fixture run bolt_normal json | 0 | 0 | 2060 | 2060 | PASS |
| fixture run bolt_normal text | 0 | 0 | 1303 | 1303 | PASS |
| fixture run bolt_hsb_friction json | 0 | 0 | 1350 | 1350 | PASS |
| fixture run bolt_hsb_friction text | 0 | 0 | 999 | 999 | PASS |
| fixture run column_buckling json | 0 | 0 | 1758 | 1758 | PASS |
| fixture run column_buckling text | 0 | 0 | 1194 | 1194 | PASS |
| fixture unit variant | 0 | 0 | 2558 | 2558 | PASS |
| fixture broken grade | 2 | 2 | 0 | 0 | PASS |
| fixture forbidden slot | 2 | 2 | 0 | 0 | PASS |
| fixture bad forces | 2 | 2 | 0 | 0 | PASS |
| fixture missing required | 2 | 2 | 0 | 0 | PASS |
| fixture bad group | 2 | 2 | 0 | 0 | PASS |
| fixture a5 out of range | 1 | 1 | 0 | 0 | PASS |
| fixture bench json | 0 | 0 | 2000 | 2000 | PASS |
| fixture selfcheck json | 0 | 0 | 7844 | 7844 | PASS |
| fixture report | 0 | 0 | 147 | 147 | PASS |
| bench parse | 0 | 0 | 1098 | 1098 | PASS |
| bench parse json | 0 | 0 | 5747 | 5747 | PASS |
| bench audit | 0 | 0 | 1228 | 1228 | PASS |
| bench audit json | 0 | 0 | 5304 | 5304 | PASS |
| bench all text | 1 | 1 | 3252 | 3252 | PASS |
| bench all json | 1 | 1 | 11903 | 11903 | PASS |
| bench all markdown | 1 | 1 | 879 | 879 | PASS |
| bench all allow | 0 | 0 | 3348 | 3348 | PASS |
| bench sweep | 0 | 0 | 1599 | 1599 | PASS |
| bench sweep json | 0 | 0 | 4452 | 4452 | PASS |
| bench sweep markdown | 2 | 2 | 0 | 0 | PASS |
