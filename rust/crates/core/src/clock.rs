//! 统一时区：默认 `Asia/Shanghai`，可用标准环境变量 `TZ` 覆盖。
//!
//! 内置 chrono-tz 时区库，不依赖系统 `/usr/share/zoneinfo`，
//! 因此在 scratch 容器等无 tzdata 的环境中也能得到正确本地时间。

use chrono::{DateTime, FixedOffset, Local};

pub fn tz_name() -> String {
    std::env::var("TZ")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Asia/Shanghai".to_string())
}

/// 当前本地时间（带固定偏移，便于格式化/RFC3339）。
pub fn now() -> DateTime<FixedOffset> {
    let name = tz_name();
    if let Ok(tz) = name.parse::<chrono_tz::Tz>() {
        chrono::Utc::now().with_timezone(&tz).fixed_offset()
    } else {
        Local::now().fixed_offset()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Datelike;

    #[test]
    fn timezone_resolution() {
        std::env::remove_var("TZ");
        assert_eq!(tz_name(), "Asia/Shanghai");
        assert_eq!(now().offset().local_minus_utc(), 8 * 3600);
        std::env::set_var("TZ", "America/New_York");
        assert!(now().year() >= 2020);
        std::env::remove_var("TZ");
        assert_eq!(tz_name(), "Asia/Shanghai");
    }
}
