//! In-process benchmark driver used by harness/bench_harness.py.
//! Mirrors speccalc-cli examples/inproc_bench.rs: loops sdc_cli::run_captured
//! (the same entry point as the CLI, stdout/stderr captured to memory).

use std::hint::black_box;
use std::time::Instant;

fn stats(mut xs: Vec<f64>) -> (f64, f64, f64) {
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = xs.len();
    let median = if n % 2 == 1 {
        xs[n / 2]
    } else {
        (xs[n / 2 - 1] + xs[n / 2]) / 2.0
    };
    let p90 = xs[((n as f64) * 0.9) as usize];
    (median, xs[0], p90)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut mode = String::new();
    let mut n: usize = 40;
    let mut argv_json: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--mode" => {
                i += 1;
                mode = args[i].clone();
            }
            "--n" => {
                i += 1;
                n = args[i].parse().expect("--n must be an integer");
            }
            "--argv" => {
                i += 1;
                argv_json = Some(args[i].clone());
            }
            other => panic!("unknown argument {other}"),
        }
        i += 1;
    }
    if mode != "inproc" {
        panic!("unknown mode {mode}");
    }
    let parsed =
        organ_core::json::parse(argv_json.as_deref().expect("--argv required")).expect("argv json");
    let argv: Vec<String> = parsed
        .as_array()
        .expect("argv must be an array")
        .iter()
        .map(organ_core::json::py_str)
        .collect();
    for _ in 0..2 {
        let _ = sdc_cli::run_captured(&argv);
    }
    let mut times: Vec<f64> = Vec::with_capacity(n);
    for _ in 0..n {
        let t0 = Instant::now();
        let (code, out, err) = sdc_cli::run_captured(&argv);
        let dt = t0.elapsed().as_secs_f64() * 1000.0;
        black_box(code);
        black_box(out.len());
        black_box(err.len());
        times.push(dt);
    }
    let (median, min, p90) = stats(times);
    println!(
        "{{\"mode\":\"{}\",\"n\":{},\"median_ms\":{:.4},\"min_ms\":{:.4},\"p90_ms\":{:.4}}}",
        mode, n, median, min, p90
    );
}
