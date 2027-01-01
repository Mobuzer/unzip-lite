//! 运行时中英文文案翻译（默认中文，安装时选择 English 后开启）。
//! 词条与生成逻辑见 `crates/unzip-core/src/i18n_table.rs`。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn set_english(on: bool) {
    ENGLISH.store(on, Ordering::Relaxed);
}

pub fn is_english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

struct Pattern {
    zh: Vec<&'static str>,
    en: Vec<&'static str>,
    weight: usize,
}

struct Tables {
    exact: HashMap<&'static str, &'static str>,
    patterns: Vec<Pattern>,
}

fn split_placeholders(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if let Some(rel) = s[i..].find('}') {
                let end = i + rel;
                if !s[i + 1..end].contains('{') {
                    out.push(&s[start..i]);
                    i = end + 1;
                    start = i;
                    continue;
                }
            }
        }
        i += 1;
    }
    out.push(&s[start..]);
    out
}

fn tables() -> &'static Tables {
    static CELL: OnceLock<Tables> = OnceLock::new();
    CELL.get_or_init(|| {
        let mut exact = HashMap::with_capacity(crate::i18n_table::EN.len());
        let mut patterns = Vec::new();
        for &(zh, en) in crate::i18n_table::EN {
            if zh.contains('{') && zh.contains('}') {
                let zs = split_placeholders(zh);
                let es = split_placeholders(en);
                if zs.len() > 1 && zs.len() == es.len() {
                    let weight: usize = zs.iter().map(|x| x.chars().count()).sum();
                    patterns.push(Pattern {
                        zh: zs,
                        en: es,
                        weight,
                    });
                }
            }
            exact.insert(zh, en);
        }
        // 更具体的模板优先匹配，避免短模板抢先。
        patterns.sort_by_key(|a| std::cmp::Reverse(a.weight));
        Tables { exact, patterns }
    })
}

fn translate_once(s: &str, depth: u8) -> Option<String> {
    let t = tables();
    if let Some(&v) = t.exact.get(s) {
        return Some(v.to_string());
    }
    if depth >= 4 {
        return None;
    }
    for p in &t.patterns {
        let n = p.zh.len() - 1;
        let seg0 = p.zh[0];
        let segn = p.zh[n];
        if !s.starts_with(seg0) || !s.ends_with(segn) {
            continue;
        }
        if s.len() < seg0.len() + segn.len() {
            continue;
        }
        let mut body = &s[seg0.len()..s.len() - segn.len()];
        let mut caps: Vec<&str> = Vec::with_capacity(n);
        let mut ok = true;
        for &mid in &p.zh[1..n] {
            if mid.is_empty() {
                caps.push("");
                continue;
            }
            if let Some(pos) = body.find(mid) {
                caps.push(&body[..pos]);
                body = &body[pos + mid.len()..];
            } else {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        caps.push(body);
        let mut out = String::new();
        out.push_str(p.en[0]);
        for (i, cap) in caps.iter().enumerate() {
            let piece = if cap.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
                translate_once(cap, depth + 1).unwrap_or_else(|| (*cap).to_string())
            } else {
                (*cap).to_string()
            };
            out.push_str(&piece);
            if let Some(seg) = p.en.get(i + 1) {
                out.push_str(seg);
            }
        }
        return Some(out);
    }
    None
}

/// 查表把中文文案翻成英文（不受当前界面语言开关影响）；找不到词条时返回 None。
/// 供自动化测试检查词条覆盖情况使用。
pub fn translate_to_english(s: &str) -> Option<String> {
    if s.is_empty() || !s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
        return None;
    }
    translate_once(s, 0)
}

/// 把中文文案翻成英文；未开启英文或找不到词条时原样返回。
pub fn tr(s: &str) -> String {
    if !is_english() || s.is_empty() {
        return s.to_string();
    }
    if !s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
        return s.to_string();
    }
    translate_once(s, 0).unwrap_or_else(|| s.to_string())
}

/// 静态文案精确查表：返回静态字符串引用，便于直接传给要求 &str 的界面/slint 接口。
pub fn tr_static(s: &'static str) -> &'static str {
    if !is_english() || s.is_empty() {
        return s;
    }
    if !s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
        return s;
    }
    tables().exact.get(s).copied().unwrap_or(s)
}

/// 把一段已经格式化好的中文文案翻译成英文。
pub fn tr_done(s: String) -> String {
    if !is_english() {
        return s;
    }
    if s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
        translate_once(&s, 0).unwrap_or(s)
    } else {
        s
    }
}

#[macro_export]
macro_rules! t {
    ($s:literal) => {
        $crate::i18n::tr($s)
    };
}

#[macro_export]
macro_rules! trf {
    ($fmt:literal $(, $($arg:tt)*)?) => {
        $crate::i18n::tr_done(format!($fmt $(, $($arg)*)?))
    };
}
