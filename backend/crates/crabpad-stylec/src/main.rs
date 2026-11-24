use std::path::Path;

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 2 { return Err("usage: crabpad-stylec <input.css> <new-output.tbl>".into()); }
    let source = std::fs::read_to_string(&args[0]).map_err(|error| format!("{}: {error}", args[0]))?;
    let compiled = crabpad_stylec::compile_named(&source, &args[0])?;
    let output = Path::new(&args[1]);
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(output)
        .map_err(|error| format!("{}: {error}", output.display()))?;
    use std::io::Write;
    file.write_all(compiled.as_bytes()).map_err(|error| format!("{}: {error}", output.display()))?;
    println!("stylec: PASS rows={} {}", compiled.lines().count(), output.display());
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("stylec: FAIL {error}");
        std::process::exit(1);
    }
}
