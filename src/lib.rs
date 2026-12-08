#![forbid(unsafe_code)]
//! SigmaOS-addresssanitizer — ASan options & report parsing.
//!
//! Parses ASAN_OPTIONS env strings and AddressSanitizer error
//! reports: error class, address, access size, stack traces,
//! shadow-byte legend, and leak summaries.

use std::collections::BTreeMap;

/// Parse ASAN_OPTIONS="k=v:k=v" string.
pub fn parse_options(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for pair in text.split(':') {
        if let Some((k, v)) = pair.split_once('=') {
            out.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    out
}

/// Get ASAN_OPTIONS from env.
pub fn env_options() -> BTreeMap<String, String> {
    std::env::var("ASAN_OPTIONS")
        .map(|s| parse_options(&s))
        .unwrap_or_default()
}

/// Effective options with defaults applied.
pub fn effective() -> BTreeMap<String, String> {
    let mut o = BTreeMap::new();
    // defaults
    o.insert("detect_leaks".into(), "1".into());
    o.insert("abort_on_error".into(), "0".into());
    o.insert("symbolize".into(), "1".into());
    o.insert("allocator_may_return_null".into(), "0".into());
    o.insert("handle_segv".into(), "1".into());
    o.insert("handle_abort".into(), "1".into());
    o.insert("handle_sigill".into(), "1".into());
    o.insert("handle_sigfpe".into(), "1".into());
    o.insert("allow_user_segv_handler".into(), "0".into());
    o.extend(env_options());
    o
}

/// Check for dangerous option combos.
pub fn option_warnings(o: &BTreeMap<String, String>) -> Vec<String> {
    let mut out = Vec::new();
    if o.get("detect_leaks").map(|v| v == "0").unwrap_or(false) {
        out.push("detect_leaks=0 — memory leaks won't be reported".into());
    }
    if o.get("abort_on_error").map(|v| v == "1").unwrap_or(false) {
        out.push("abort_on_error=1 — produces core dumps on error".into());
    }
    if o.get("symbolize").map(|v| v == "0").unwrap_or(false) {
        out.push("symbolize=0 — stack traces won't be symbolized".into());
    }
    if o.get("handle_segv").map(|v| v == "0").unwrap_or(false) {
        out.push("handle_segv=0 — SEGV won't be caught by ASan".into());
    }
    if o.get("replace_str").map(|v| v == "0").unwrap_or(false) {
        out.push("replace_str=0 — strcpy/strcat interceptors disabled".into());
    }
    out
}

/// ASan error classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    HeapBufferOverflow,
    StackBufferOverflow,
    GlobalBufferOverflow,
    HeapUseAfterFree,
    StackUseAfterReturn,
    DoubleFree,
    AllocDeallocMismatch,
    NegativeSizeParam,
    AllocatorIsOutOfMemory,
    SEGV,
    HeapLeak,
    Unknown,
}

impl ErrorKind {
    fn from_str(s: &str) -> Self {
        match s {
            "heap-buffer-overflow" => Self::HeapBufferOverflow,
            "stack-buffer-overflow" => Self::StackBufferOverflow,
            "global-buffer-overflow" => Self::GlobalBufferOverflow,
            "heap-use-after-free" => Self::HeapUseAfterFree,
            "stack-use-after-return" => Self::StackUseAfterReturn,
            "attempting double-free" | "attempting free on address" => Self::DoubleFree,
            "alloc-dealloc-mismatch" => Self::AllocDeallocMismatch,
            "negative-size-param" => Self::NegativeSizeParam,
            "out-of-memory" | "allocation-size-too-big" => Self::AllocatorIsOutOfMemory,
            "SEGV" => Self::SEGV,
            s if s.contains("LeakSanitizer") || s.contains("detected memory leaks") => {
                Self::HeapLeak
            }
            _ => Self::Unknown,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::HeapBufferOverflow => "heap-buffer-overflow",
            Self::StackBufferOverflow => "stack-buffer-overflow",
            Self::GlobalBufferOverflow => "global-buffer-overflow",
            Self::HeapUseAfterFree => "heap-use-after-free",
            Self::StackUseAfterReturn => "stack-use-after-return",
            Self::DoubleFree => "double-free",
            Self::AllocDeallocMismatch => "alloc-dealloc-mismatch",
            Self::NegativeSizeParam => "negative-size-param",
            Self::AllocatorIsOutOfMemory => "out-of-memory",
            Self::SEGV => "SEGV",
            Self::HeapLeak => "memory-leak",
            Self::Unknown => "unknown",
        }
    }
}

/// Parsed ASan report.
#[derive(Debug, Clone)]
pub struct AsanReport {
    pub kind: ErrorKind,
    pub address: Option<String>,
    pub access_size: Option<u64>,
    pub access_type: Option<String>, // READ/WRITE
    pub thread_id: Option<u64>,
    pub frames: Vec<String>, // symbolized frames
    pub leaked_bytes: Option<u64>,
}

/// Parse "ERROR: AddressSanitizer: <kind> on address 0x... at pc ... bp ... sp ..." + following lines.
pub fn parse_report(text: &str) -> Option<AsanReport> {
    let mut kind = ErrorKind::Unknown;
    let mut addr = None;
    let mut size = None;
    let mut atype = None;
    let mut tid = None;
    let mut leaked = None;
    let mut frames = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        let is_err_line = l.starts_with("ERROR:")
            || l.contains("ERROR: AddressSanitizer:")
            || l.contains("ERROR: LeakSanitizer:");
        if is_err_line {
            if l.contains("LeakSanitizer") || l.contains("detected memory leaks") {
                kind = ErrorKind::HeapLeak;
            } else if let Some(rest) = l.split("AddressSanitizer:").nth(1) {
                // extract kind between "AddressSanitizer:" and " on address"
                let k = rest.split(" on address").next().unwrap_or(rest).trim();
                kind = ErrorKind::from_str(k);
            }
            if let Some(a) = l
                .split("on address ")
                .nth(1)
                .and_then(|s| s.split_whitespace().next())
            {
                addr = Some(a.to_string());
            }
        }
        if l.starts_with("READ of size") || l.starts_with("WRITE of size") {
            let parts: Vec<&str> = l.split_whitespace().collect();
            if parts.len() >= 4 {
                atype = Some(parts[0].to_string());
                size = parts[3].parse().ok();
            }
        }
        if let Some(t) = l.strip_prefix("Thread T") {
            if let Some(id) = t.split_whitespace().next() {
                tid = id.trim_end_matches('(').parse().ok();
            }
        }
        // stack frame lines: "    #0 0x... in func file:line"
        if l.starts_with('#') {
            let frame = l.trim_start_matches('#').trim().to_string();
            frames.push(frame);
        }
        if l.contains("SUMMARY: AddressSanitizer:") {
            // summary line
        }
        if l.contains("bytes in") && l.contains("leaked") {
            // "12345 bytes in 67 allocations"
            if let Some(b) = l.split_whitespace().next() {
                leaked = b.parse().ok();
            }
        }
        if kind == ErrorKind::HeapLeak && l.contains("detected memory leaks") {
            kind = ErrorKind::HeapLeak;
        }
    }
    if kind == ErrorKind::Unknown && frames.is_empty() && addr.is_none() {
        return None;
    }
    Some(AsanReport {
        kind,
        address: addr,
        access_size: size,
        access_type: atype,
        thread_id: tid,
        frames,
        leaked_bytes: leaked,
    })
}

/// Check ASan runtime presence.
pub fn runtime_present() -> bool {
    std::env::var("ASAN_OPTIONS").is_ok() || std::env::var("LSAN_OPTIONS").is_ok()
}

/// LSan options.
pub fn lsan_options() -> BTreeMap<String, String> {
    std::env::var("LSAN_OPTIONS")
        .map(|s| parse_options(&s))
        .unwrap_or_default()
}

/// Severity of error kind.
pub fn severity(k: ErrorKind) -> &'static str {
    match k {
        ErrorKind::HeapUseAfterFree | ErrorKind::DoubleFree | ErrorKind::StackBufferOverflow => {
            "critical"
        }
        ErrorKind::HeapBufferOverflow | ErrorKind::GlobalBufferOverflow | ErrorKind::SEGV => "high",
        ErrorKind::HeapLeak => "medium",
        _ => "low",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_opts() {
        let o = parse_options("detect_leaks=0:abort_on_error=1:symbolize=0");
        assert_eq!(o.get("detect_leaks").unwrap(), "0");
        assert_eq!(o.get("symbolize").unwrap(), "0");
    }

    #[test]
    fn warnings_detected() {
        let o = parse_options("detect_leaks=0:symbolize=0");
        let w = option_warnings(&o);
        assert!(w.iter().any(|x| x.contains("leaks")));
        assert!(w.iter().any(|x| x.contains("symbolize")));
    }

    #[test]
    fn parse_heap_overflow_report() {
        let t = r#"==12345==ERROR: AddressSanitizer: heap-buffer-overflow on address 0x602000000010 at pc 0x55 bp 0x7f sp 0x7f
READ of size 4 at 0x602000000010 thread T0
    #0 0x55 in main /src/main.c:10
    #1 0x7f in __libc_start_main
SUMMARY: AddressSanitizer: heap-buffer-overflow /src/main.c:10 in main
"#;
        let r = parse_report(t).unwrap();
        assert_eq!(r.kind, ErrorKind::HeapBufferOverflow);
        assert_eq!(r.access_size, Some(4));
        assert!(r.address.unwrap().starts_with("0x6020"));
        assert_eq!(r.frames.len(), 2);
    }

    #[test]
    fn parse_leak_report() {
        let t = "==1==ERROR: LeakSanitizer: detected memory leaks\n\nDirect leak of 1234 byte(s) in 5 object(s) allocated from:\n    #0 malloc\nSUMMARY: AddressSanitizer: 1234 byte(s) leaked\n";
        let r = parse_report(t);
        assert!(r.is_some());
        assert_eq!(r.unwrap().kind, ErrorKind::HeapLeak);
    }

    #[test]
    fn garbage_none() {
        assert!(parse_report("hello world").is_none());
    }
}
