use std::process::ExitCode;
fn main() -> ExitCode {
    let a: Vec<String> = std::env::args().skip(2).collect();
    wtmp::last::main(&a)
}
