//! Minimal CLI over txtlens-core for verification and benchmarking.
//!
//! Usage:
//!   txtlens-cli info   <file>
//!   txtlens-cli head   <file> [lines]
//!   txtlens-cli tail   <file> [lines]
//!   txtlens-cli search <file> <needle> [limit]

use std::process::ExitCode;
use txtlens_core::Document;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let usage = "usage: txtlens-cli <info|head|tail|search> <file> [args...]";
    let (command, file) = match args {
        [command, file, ..] => (command.as_str(), file.as_str()),
        _ => return Err(usage.to_string()),
    };
    let doc = Document::open(file).map_err(|e| format!("cannot open {file}: {e}"))?;
    match command {
        "info" => {
            println!("path: {file}");
            println!("size: {} bytes", doc.file_size());
            println!("encoding: {}", doc.encoding_name());
            println!("lines: {}", doc.line_count());
        }
        "head" | "tail" => {
            let count: usize = parse_optional(args.get(2), 10)?;
            let total = doc.line_count();
            let range = if command == "head" {
                0..count.min(total)
            } else {
                total.saturating_sub(count)..total
            };
            for line in range {
                if let Some(text) = doc.line_text(line) {
                    println!("{text}");
                }
            }
        }
        "search" => {
            let needle = args.get(2).ok_or(usage)?;
            let limit: usize = parse_optional(args.get(3), 100)?;
            for hit in doc.search(needle, limit) {
                // 1-based line number for humans, byte offset for machines.
                println!("{}:{}", hit.line + 1, hit.byte_offset);
            }
        }
        _ => return Err(usage.to_string()),
    }
    Ok(())
}

fn parse_optional(value: Option<&String>, default: usize) -> Result<usize, String> {
    match value {
        None => Ok(default),
        Some(v) => v.parse().map_err(|_| format!("not a number: {v}")),
    }
}
