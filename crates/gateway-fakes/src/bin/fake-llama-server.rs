//! The fake llama-server program; see `gateway_fakes::llama`.

use gateway_fakes::llama::Ending;

fn main() -> std::process::ExitCode {
    match gateway_fakes::llama::main(std::env::args_os().skip(1)) {
        Ending::Code(code) => code,
        // A full 32-bit code, such as a Windows crash code.
        Ending::Raw(code) => std::process::exit(i32::from_ne_bytes(code.to_ne_bytes())),
    }
}
