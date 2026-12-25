//! Compress the Office bundle ZIP with zstd level 1 for single-file distribution.
//! Usage: cargo run --example office-pack -- <in.zip> <out.zip.zst>
use std::env;
use std::fs::File;
use std::io::{BufReader, BufWriter, copy};

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: office-pack <in.zip> <out.zip.zst>");
        std::process::exit(2);
    }
    let inp = File::open(&args[1]).expect("open zip");
    let out = File::create(&args[2]).expect("create zst");
    let mut enc = zstd::stream::Encoder::new(BufWriter::new(out), 1).expect("zstd encoder");
    copy(&mut BufReader::new(inp), &mut enc).expect("compress");
    enc.finish().expect("finish");
}
