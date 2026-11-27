#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::net::TcpStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn env_or(key: &str, def: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| def.to_string())
}

/// 把编译期内嵌的前端资源释放到临时目录，返回目录（供打包后的单文件使用）。
fn extract_embedded_static() -> Option<PathBuf> {
    use include_dir::{include_dir, Dir};
    use std::path::Path;
    static ASSETS: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../../../static");

    fn write_dir(dir: &Dir, base: &Path) {
        for f in dir.files() {
            let p = base.join(f.path());
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&p, f.contents());
        }
        for d in dir.dirs() {
            write_dir(d, base);
        }
    }

    let base = std::env::temp_dir().join(format!(
        "workday-static-{}-{}",
        env!("CARGO_PKG_VERSION"),
        std::process::id()
    ));
    if std::fs::create_dir_all(&base).is_err() {
        return None;
    }
    write_dir(&ASSETS, &base);
    if base.join("index.html").is_file() {
        Some(base)
    } else {
        None
    }
}

fn default_static_dir() -> PathBuf {
    if let Ok(v) = std::env::var("WORKDAY_STATIC") {
        if !v.is_empty() {
            return PathBuf::from(v);
        }
    }
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
    let beside = exe_dir.join("static");
    if beside.is_dir() {
        return beside;
    }
    let cwd = PathBuf::from("static");
    if cwd.is_dir() {
        return cwd;
    }
    extract_embedded_static().unwrap_or_else(|| PathBuf::from("static"))
}

fn wait_ready(port: u16, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    false
}

const COMPAT_ENV: &[(&str, &str)] = &[
    ("WEBKIT_DISABLE_COMPOSITING_MODE", "1"),
    ("LIBGL_ALWAYS_SOFTWARE", "1"),
    ("GDK_BACKEND", "x11"),
];

fn reexec_with_compat_env() {
    if std::env::var_os("WORKDAY_ENV_READY").is_some() {
        return;
    }
    let missing = COMPAT_ENV
        .iter()
        .any(|(k, _)| std::env::var_os(k).is_none());
    if !missing {
        return;
    }
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return,
    };
    let mut cmd = std::process::Command::new(exe);
    for (k, v) in std::env::vars() {
        cmd.env(k, v);
    }
    for (k, v) in COMPAT_ENV {
        cmd.env(k, v);
    }
    cmd.env("WORKDAY_ENV_READY", "1");
    match cmd.status() {
        Ok(s) => std::process::exit(s.code().unwrap_or(0)),
        Err(e) => eprintln!("重启以应用兼容环境变量失败: {e}"),
    }
}

fn main() {
    reexec_with_compat_env();

    let port: u16 = env_or("WORKDAY_PORT", "8686").parse().unwrap_or(8686);
    let static_dir = default_static_dir();

    let sd = static_dir.clone();
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
            Ok(rt) => rt,
            Err(e) => {
                eprintln!("创建运行时失败: {e}");
                return;
            }
        };
        rt.block_on(async move {
            if let Err(e) = workday_server::serve("127.0.0.1", port, sd).await {
                eprintln!("内嵌服务异常: {e}");
            }
        });
    });

    if !wait_ready(port, Duration::from_secs(20)) {
        eprintln!("内嵌服务启动超时（端口 {port}）");
        std::process::exit(1);
    }
    println!("内嵌服务就绪: http://127.0.0.1:{port}");

    if env_or("WORKDAY_HEADLESS", "0") == "1" {
        println!("WORKDAY_HEADLESS=1：仅运行服务，不创建窗口");
        loop {
            std::thread::sleep(Duration::from_secs(3600));
        }
    }

    tauri::Builder::default()
        .setup(move |app| {
            let url = format!("http://127.0.0.1:{port}");
            let parsed: tauri::Url = url.parse().expect("非法窗口地址");
            tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::External(parsed))
                .title("智能排班系统")
                .inner_size(1440.0, 960.0)
                .min_inner_size(900.0, 600.0)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("启动桌面窗口失败");
}
