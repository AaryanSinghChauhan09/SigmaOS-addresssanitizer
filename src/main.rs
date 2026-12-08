#![forbid(unsafe_code)]
use std::env;
use std::fs;

fn main() {
    let args: Vec<String> = env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("options") => {
            let o = addresssanitizer::effective();
            for (k, v) in &o {
                println!("{k}={v}");
            }
            for w in addresssanitizer::option_warnings(&o) {
                eprintln!("warn: {w}");
            }
        }
        Some("report") if args.len() > 2 => match fs::read_to_string(&args[2]) {
            Ok(t) => match addresssanitizer::parse_report(&t) {
                Some(r) => println!(
                    "kind={} addr={:?} access={:?} frames={}",
                    r.kind.label(),
                    r.address,
                    r.access_size.map(|s| format!("{}B", s)),
                    r.frames.len()
                ),
                None => println!("no ASan report found"),
            },
            Err(e) => eprintln!("error: {e}"),
        },
        _ => println!("usage: {} [options|report <file>]", args[0]),
    }
}
