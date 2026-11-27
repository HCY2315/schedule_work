use std::path::PathBuf;

fn env_or(key: &str, def: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| def.to_string())
}

#[tokio::main]
async fn main() {
    let host = env_or("WORKDAY_HOST", "127.0.0.1");
    let port: u16 = env_or("WORKDAY_PORT", "8686").parse().unwrap_or(8686);
    let static_dir = PathBuf::from(env_or("WORKDAY_STATIC", "static"));
    println!("排班系统已启动(Rust): http://{host}:{port}");
    println!("数据文件: {}", workday_core::db::db_path().display());
    if let Err(e) = workday_server::serve(&host, port, static_dir).await {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
