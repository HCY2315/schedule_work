//! 备份/还原往返测试（独立测试二进制，避免 WORKDAY_DB 环境变量并行污染）。

use rusqlite::Connection;

#[test]
fn backup_and_restore_roundtrip() {
    let dir = std::env::temp_dir().join(format!(
        "workday-brt-{}-{}",
        std::process::id(),
        chrono::Local::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("data.db");
    std::env::set_var("WORKDAY_DB", &db);

    workday_core::db::init_db().unwrap();
    let conn = workday_core::db::connect().unwrap();
    conn.execute("INSERT INTO rosters(id,name) VALUES(1,'R')", []).unwrap();
    conn.execute(
        "INSERT INTO persons(id,roster_id,name,code,perm_ids,status) VALUES(1,1,'甲','C1','[]','active')",
        [],
    )
    .unwrap();
    drop(conn);

    let name = workday_core::backup::run_once(&dir, 5, true)
        .unwrap()
        .expect("应生成备份");
    let name = name.file_name().unwrap().to_string_lossy().to_string();
    println!("  备份: {}", name);

    // 修改数据
    let conn = workday_core::db::connect().unwrap();
    conn.execute(
        "INSERT INTO persons(id,roster_id,name,code,perm_ids,status) VALUES(2,1,'乙','C2','[]','active')",
        [],
    )
    .unwrap();
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM persons", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 2);
    drop(conn);

    // 还原
    workday_core::backup::restore(&dir, &name).unwrap();
    let conn = workday_core::db::connect().unwrap();
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM persons", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1, "还原后应回到备份时状态");
    // 还原前会自动生成安全备份
    let list = workday_core::backup::list(&dir);
    assert!(list.len() >= 2, "还原前应自动备份当前数据: {:?}", list);
    drop(conn);

    // 损坏的备份应被拒绝
    let bad = format!("data-20200101-000000.db");
    std::fs::write(dir.join(&bad), b"this is not a sqlite database").unwrap();
    let err = workday_core::backup::restore(&dir, &bad).unwrap_err();
    assert!(err.contains("损坏") || err.contains("失败"), "应拒绝损坏备份: {}", err);
    println!("  还原/安全备份/损坏拒绝: OK");

    let _ = std::fs::remove_dir_all(&dir);
    std::env::remove_var("WORKDAY_DB");
}
