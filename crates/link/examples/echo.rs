//! `echo <server> <code>`: answers panels with what they sent. Used to test both halves together.
use std::sync::Arc;

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let code = sheetlog_link::Code::parse(&a[2]).expect("a valid code");
    let handler: sheetlog_link::Handler = Arc::new(|_, method, params| match method {
        "echo" => Ok(params.to_string()),
        "big" => Ok(format!("\"{}\"", "é".repeat(1_500_000))),
        "slow" => { std::thread::sleep(std::time::Duration::from_millis(300)); Ok("1".into()) }
        "panic" => panic!("on purpose"),
        _ => Err("No such thing".into()),
    });
    let link = sheetlog_link::connect(&sheetlog_link::check_address(&a[1]).expect("a valid address"), code, handler, || {});
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        link.announce("changed");
    }
}
