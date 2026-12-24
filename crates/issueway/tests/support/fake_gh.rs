//! Stands in for `gh` in the tests: it writes down what it is given and answers from the files of the folder `FAKE_GH`.

use std::io::{Read as _, Write as _};

fn main() {
    let Some(dir) = std::env::var_os("FAKE_GH").map(std::path::PathBuf::from) else {
        std::process::exit(2);
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut input = String::new();
    if args.iter().any(|a| a == "--body-file") {
        let _ = std::io::stdin().read_to_string(&mut input);
    }
    if let Ok(mut log) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("log"))
    {
        let _ = writeln!(log, "{} <{input}>", args.join(" "));
    }
    let fail = |said: &str| {
        eprintln!("{said}");
        std::process::exit(1);
    };
    if let Ok(said) = std::fs::read_to_string(dir.join("fail")) {
        fail(&said);
    }
    let word = |at: usize| args.get(at).map_or("", String::as_str);
    let file = match word(1) {
        "view" if args.iter().any(|a| a.contains("comments")) => format!("full-{}", word(2)),
        "view" => format!("state-{}", word(2)),
        other => other.to_owned(),
    };
    match std::fs::read_to_string(dir.join(file)) {
        Ok(text) => print!("{text}"),
        Err(_) if word(1) == "view" => fail(
            "GraphQL: Could not resolve to an issue or pull request with the number of that.",
        ),
        Err(_) => {}
    }
}
