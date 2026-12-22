//! weber-compile: compile .component.html / .document.html files to
//! Rust. Usage: weber-compile --backend engine|code|macro <input...> -o <dir>

use std::path::PathBuf;

use compiler::{Backend, Kind, classify, compile_component, compile_document};

fn main() {
    let mut backend = Backend::Engine;
    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut out_dir: Option<PathBuf> = None;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--backend" => {
                backend = match args.next().as_deref() {
                    Some("engine") => Backend::Engine,
                    Some("code") => Backend::Code,
                    Some("macro") => Backend::Macro,
                    other => {
                        eprintln!("unknown backend {other:?}; expected engine|code|macro");
                        std::process::exit(2);
                    }
                };
            }
            "-o" | "--out-dir" => out_dir = args.next().map(PathBuf::from),
            _ => inputs.push(PathBuf::from(arg)),
        }
    }
    let Some(out_dir) = out_dir else {
        eprintln!("usage: weber-compile [--backend engine|code|macro] <files-or-dirs> -o <dir>");
        std::process::exit(2);
    };

    let mut files: Vec<PathBuf> = Vec::new();
    for input in &inputs {
        if input.is_dir() {
            for entry in std::fs::read_dir(input).expect("read input dir") {
                let path = entry.expect("dir entry").path();
                if classify(&path).is_some() {
                    files.push(path);
                }
            }
        } else {
            files.push(input.clone());
        }
    }

    std::fs::create_dir_all(&out_dir).expect("create out dir");
    for file in files {
        let source = std::fs::read_to_string(&file).expect("read source");
        let Some(kind) = classify(&file) else {
            continue;
        };
        let (name, emitted) = match &kind {
            Kind::Component(name) => (name.clone(), compile_component(name, &source, backend)),
            Kind::Document(name) => (name.clone(), compile_document(name, &source)),
        };
        let emitted = match emitted {
            Ok(e) => e,
            Err(e) => {
                eprintln!("{}: {e}", file.display());
                std::process::exit(1);
            }
        };
        let out = out_dir.join(format!("{name}.rs"));
        std::fs::write(&out, emitted).expect("write output");
        println!("{} -> {}", file.display(), out.display());
    }
}
