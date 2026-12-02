//! pscat-mcp — pscat as MCP tools. The server is `src/mcp_server.rs`,
//! shared with `pscat mcp` (#569).

#[path = "../mcp_server.rs"]
mod mcp_server;

fn main() -> std::process::ExitCode {
    // The options are text: an argument that is not UTF-8 is a usage error
    // (status 2, as `mcp_server::run` gives a bad option), not a panic (#1597).
    let mut args = Vec::new();
    for arg in std::env::args_os().skip(1) {
        match arg.into_string() {
            Ok(arg) => args.push(arg),
            Err(arg) => {
                eprintln!("pscat-mcp: an argument is not valid UTF-8: {arg:?}");
                return std::process::ExitCode::from(2);
            }
        }
    }
    mcp_server::run(args.into_iter())
}
