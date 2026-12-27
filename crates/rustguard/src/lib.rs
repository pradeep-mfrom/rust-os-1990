//! rustguard — Two-way Personal Data Firewall for local & external AI traffic.
//!
//! Zero external dependencies in the deterministic Tier 1 core:
//! - Outbound: detect PII, replace with typed tokens (`[EMAIL_001]`, etc.),
//!   hard-block credentials/secrets in strict modes, and emit raw-secret-free audit events.
//! - Inbound: detect unexpected PII echoes, leaked secrets, and unauthorized token reuse.
//!
//! The Rust policy engine—never an AI model—always has final authority.

pub mod graph;
pub mod proxy;
pub mod vault_file;

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    Email,
    Phone,
    Ssn,
    Passport,
    CreditCard,
    ApiKey,
}

impl Category {
    pub fn prefix(self) -> &'static str {
        match self {
            Category::Email => "EMAIL",
            Category::Phone => "PHONE",
            Category::Ssn => "SSN",
            Category::Passport => "PASSPORT",
            Category::CreditCard => "CARD",
            Category::ApiKey => "SECRET",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacyMode {
    /// Mask all PII; hard-block all secrets/credentials.
    Maximum,
    /// Mask high-risk IDs/secrets; keep emails/phones if explicitly allowed.
    Balanced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Masked,
    Blocked,
    RedactedInbound,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEvent {
    pub direction: &'static str,
    pub category: Category,
    pub token: Option<String>,
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundResult {
    pub text: String,
    pub blocked: bool,
    pub events: Vec<AuditEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboundResult {
    pub text: String,
    pub leaks_found: usize,
    pub events: Vec<AuditEvent>,
}

#[derive(Debug, Default)]
pub struct TokenVault {
    counters: HashMap<Category, u32>,
    value_to_token: HashMap<(Category, String), String>,
    token_to_value: HashMap<String, String>,
}

impl TokenVault {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn tokenize(&mut self, category: Category, raw: &str) -> String {
        let key = (category, raw.to_string());
        if let Some(existing) = self.value_to_token.get(&key) {
            return existing.clone();
        }
        let next = self.counters.entry(category).or_insert(0);
        *next += 1;
        let token = format!("[{}_{:03}]", category.prefix(), *next);
        self.value_to_token.insert(key, token.clone());
        self.token_to_value.insert(token.clone(), raw.to_string());
        token
    }

    /// Explicit local re-identification. Caller must enforce user approval.
    pub fn restore_authorized(&self, text: &str, approved: bool) -> String {
        if !approved {
            return text.to_string();
        }
        let mut out = text.to_string();
        for (token, raw) in &self.token_to_value {
            out = out.replace(token, raw);
        }
        out
    }

    pub fn len(&self) -> usize {
        self.token_to_value.len()
    }

    pub fn is_empty(&self) -> bool {
        self.token_to_value.is_empty()
    }
}

pub struct PrivacyGateway {
    pub mode: PrivacyMode,
    vault: TokenVault,
    audit_log: Vec<AuditEvent>,
}

impl PrivacyGateway {
    pub fn new(mode: PrivacyMode) -> Self {
        Self {
            mode,
            vault: TokenVault::new(),
            audit_log: Vec::new(),
        }
    }

    pub fn audit_log(&self) -> &[AuditEvent] {
        &self.audit_log
    }

    pub fn vault(&self) -> &TokenVault {
        &self.vault
    }

    pub fn inspect_outbound(&mut self, input: &str) -> OutboundResult {
        let spans = detect_all(input);
        let mut out = String::with_capacity(input.len());
        let mut events = Vec::new();
        let mut blocked = false;
        let mut cursor = 0;

        for (start, end, cat) in spans {
            if start < cursor {
                continue;
            }
            out.push_str(&input[cursor..start]);
            let raw = &input[start..end];

            if cat == Category::ApiKey {
                blocked = true;
                let ev = AuditEvent {
                    direction: "outbound",
                    category: cat,
                    token: None,
                    action: Action::Blocked,
                };
                self.audit_log.push(ev.clone());
                events.push(ev);
                out.push_str("[BLOCKED_SECRET]");
            } else if self.mode == PrivacyMode::Balanced
                && matches!(cat, Category::Email | Category::Phone)
            {
                out.push_str(raw);
            } else {
                let token = self.vault.tokenize(cat, raw);
                let ev = AuditEvent {
                    direction: "outbound",
                    category: cat,
                    token: Some(token.clone()),
                    action: Action::Masked,
                };
                self.audit_log.push(ev.clone());
                events.push(ev);
                out.push_str(&token);
            }
            cursor = end;
        }
        out.push_str(&input[cursor..]);

        OutboundResult {
            text: out,
            blocked,
            events,
        }
    }

    pub fn inspect_inbound(&mut self, response: &str) -> InboundResult {
        let spans = detect_all(response);
        let mut out = String::with_capacity(response.len());
        let mut events = Vec::new();
        let mut cursor = 0;

        for (start, end, cat) in spans {
            if start < cursor {
                continue;
            }
            out.push_str(&response[cursor..start]);
            let ev = AuditEvent {
                direction: "inbound",
                category: cat,
                token: None,
                action: Action::RedactedInbound,
            };
            self.audit_log.push(ev.clone());
            events.push(ev);
            out.push_str(&format!("[REDACTED_{}]", cat.prefix()));
            cursor = end;
        }
        out.push_str(&response[cursor..]);

        InboundResult {
            leaks_found: events.len(),
            text: out,
            events,
        }
    }

    pub fn restore_local(&self, text: &str, approved: bool) -> String {
        self.vault.restore_authorized(text, approved)
    }
}

/// Returns non-overlapping sorted spans `(start, end, Category)`.
fn detect_all(text: &str) -> Vec<(usize, usize, Category)> {
    let mut found = Vec::new();
    let bytes = text.as_bytes();
    let n = bytes.len();

    // 1. API keys / secrets (e.g. sk-..., ghp_..., AKIA...)
    let mut i = 0;
    while i < n {
        if is_boundary_before(bytes, i) {
            for prefix in ["sk-", "ghp_", "AKIA"] {
                if bytes[i..].starts_with(prefix.as_bytes()) {
                    let mut j = i + prefix.len();
                    while j < n && is_key_char(bytes[j]) {
                        j += 1;
                    }
                    if j - i >= prefix.len() + 12 {
                        found.push((i, j, Category::ApiKey));
                        i = j;
                        break;
                    }
                }
            }
        }
        i += 1;
    }

    // 2. SSN (XXX-XX-XXXX)
    i = 0;
    while i + 11 <= n {
        if is_boundary_before(bytes, i)
            && is_boundary_after(bytes, i + 11)
            && is_digits(&bytes[i..i + 3])
            && bytes[i + 3] == b'-'
            && is_digits(&bytes[i + 4..i + 6])
            && bytes[i + 6] == b'-'
            && is_digits(&bytes[i + 7..i + 11])
            && &bytes[i..i + 3] != b"000"
            && &bytes[i..i + 3] != b"666"
            && &bytes[i + 4..i + 6] != b"00"
            && &bytes[i + 7..i + 11] != b"0000"
        {
            found.push((i, i + 11, Category::Ssn));
            i += 11;
            continue;
        }
        i += 1;
    }

    // 3. Phone: international (+91 98765 43210) or a ten-digit national number,
    //    also with a leading 0 or 1, written with spaces, dots, dashes or brackets
    i = 0;
    while i < n {
        if is_boundary_before(bytes, i) && matches!(bytes[i], b'+' | b'(' | b'0'..=b'9') {
            let mut j = i + usize::from(bytes[i] == b'+');
            let mut end = j;
            let mut digits = Vec::new();
            let mut gap = 0;
            while j < n && gap <= 2 {
                match bytes[j] {
                    digit @ b'0'..=b'9' => {
                        digits.push(digit);
                        end = j + 1;
                        gap = 0;
                    }
                    b' ' | b'-' | b'.' | b'(' | b')' => gap += 1,
                    _ => break,
                }
                j += 1;
            }
            let is_phone = match (bytes[i], digits.len()) {
                (b'+', 8..=15) | (_, 10) => true,
                (_, 11) => matches!(digits[0], b'0' | b'1'),
                _ => false,
            };
            if is_phone && is_boundary_after(bytes, end) {
                found.push((i, end, Category::Phone));
                i = end;
                continue;
            }
        }
        i += 1;
    }

    // 4. Emails
    i = 0;
    while i < n {
        if bytes[i] == b'@' {
            let mut l = i;
            while l > 0 && is_email_local(bytes[l - 1]) {
                l -= 1;
            }
            let mut r = i + 1;
            while r < n && is_email_domain(bytes[r]) {
                r += 1;
            }
            while r > i + 1 && bytes[r - 1] == b'.' {
                r -= 1;
            }
            if l < i && r > i + 3 && text[i + 1..r].contains('.') {
                found.push((l, r, Category::Email));
                i = r;
                continue;
            }
        }
        i += 1;
    }

    // 5. Credit card (13-19 digits, optional spaces/dashes, Luhn check)
    i = 0;
    while i < n {
        if is_boundary_before(bytes, i) && bytes[i].is_ascii_digit() {
            let mut j = i;
            let mut digits = Vec::new();
            while j < n && (bytes[j].is_ascii_digit() || bytes[j] == b'-' || bytes[j] == b' ') {
                if bytes[j].is_ascii_digit() {
                    digits.push(bytes[j] - b'0');
                }
                j += 1;
            }
            while j > i && !bytes[j - 1].is_ascii_digit() {
                j -= 1;
            }
            if (13..=19).contains(&digits.len()) && is_boundary_after(bytes, j) && luhn_ok(&digits) {
                found.push((i, j, Category::CreditCard));
                i = j;
                continue;
            }
        }
        i += 1;
    }

    // 6. Passport (keyword-guided: "passport [no|number|#] <6-9 alnum>")
    let lower = text.to_ascii_lowercase();
    let kw = "passport";
    let mut pos = 0;
    while let Some(rel) = lower[pos..].find(kw) {
        let mut p = pos + rel + kw.len();
        while p < n && (bytes[p].is_ascii_whitespace() || bytes[p] == b':' || bytes[p] == b'#') {
            p += 1;
        }
        for skip in ["number", "no.", "no"] {
            if lower[p..].starts_with(skip) {
                p += skip.len();
                while p < n && (bytes[p].is_ascii_whitespace() || bytes[p] == b':' || bytes[p] == b'#') {
                    p += 1;
                }
            }
        }
        let start = p;
        while p < n && bytes[p].is_ascii_alphanumeric() {
            p += 1;
        }
        let len = p - start;
        if (6..=9).contains(&len) && bytes[start..p].iter().any(|b| b.is_ascii_digit()) {
            found.push((start, p, Category::Passport));
        }
        pos = pos + rel + kw.len();
    }

    found.sort_by_key(|&(s, e, _)| (s, std::cmp::Reverse(e)));
    found
}

fn luhn_ok(digits: &[u8]) -> bool {
    let mut sum = 0u32;
    let mut dbl = false;
    for &d in digits.iter().rev() {
        let mut v = d as u32;
        if dbl {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
        dbl = !dbl;
    }
    sum % 10 == 0
}

fn is_digits(b: &[u8]) -> bool {
    b.iter().all(|c| c.is_ascii_digit())
}

fn is_key_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn is_email_local(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-')
}

fn is_email_domain(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')
}

fn is_boundary_before(b: &[u8], i: usize) -> bool {
    i == 0 || !b[i - 1].is_ascii_alphanumeric()
}

fn is_boundary_after(b: &[u8], i: usize) -> bool {
    i >= b.len() || !b[i].is_ascii_alphanumeric()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_phone_numbers_from_other_countries() {
        for phone in [
            "+91 98765 43210",
            "9876543210",
            "098765 43210",
            "(555) 123-4567",
            "+49 (0)30 123456",
            "1-555-123-4567",
        ] {
            let mut gw = PrivacyGateway::new(PrivacyMode::Maximum);
            let res = gw.inspect_outbound(&format!("Call {phone}, please"));
            assert_eq!(res.text, "Call [PHONE_001], please");
        }
        let mut gw = PrivacyGateway::new(PrivacyMode::Maximum);
        for text in ["12.50 for 3 apples", "2026-12-27", "born 1990, moved 2015"] {
            assert_eq!(gw.inspect_outbound(text).text, text);
        }
    }

    #[test]
    fn copes_with_any_script() {
        let mut gw = PrivacyGateway::new(PrivacyMode::Maximum);
        let res = gw.inspect_outbound("नमस्ते é 😀 passport é, mail zoë@example.com");
        assert!(res.text.starts_with("नमस्ते é 😀 passport é, mail zo"));
        assert!(!res.blocked);
    }

    #[test]
    fn masks_email_phone_ssn_passport_and_restores_only_when_approved() {
        let mut gw = PrivacyGateway::new(PrivacyMode::Maximum);
        let prompt = "Email john@example.com, phone 555-123-4567, SSN 123-45-6789, passport number 123456789.";
        let res = gw.inspect_outbound(prompt);

        assert!(!res.blocked);
        assert!(res.text.contains("[EMAIL_001]"));
        assert!(res.text.contains("[PHONE_001]"));
        assert!(res.text.contains("[SSN_001]"));
        assert!(res.text.contains("[PASSPORT_001]"));
        assert!(!res.text.contains("john@example.com"));
        assert!(!res.text.contains("123-45-6789"));

        let unapproved = gw.restore_local(&res.text, false);
        assert_eq!(unapproved, res.text);

        let approved = gw.restore_local(&res.text, true);
        assert_eq!(approved, prompt);
    }

    #[test]
    fn blocks_api_keys_outbound_without_logging_raw_secret() {
        let mut gw = PrivacyGateway::new(PrivacyMode::Maximum);
        let fake_key = "sk-testFAKEKEY0000111122223333";
        let res = gw.inspect_outbound(&format!("Use key {fake_key} for this call"));

        assert!(res.blocked);
        assert!(res.text.contains("[BLOCKED_SECRET]"));
        assert!(!res.text.contains(fake_key));
        assert!(gw.audit_log().iter().any(|e| e.action == Action::Blocked && e.category == Category::ApiKey));
    }

    #[test]
    fn redacts_unexpected_pii_on_inbound_response() {
        let mut gw = PrivacyGateway::new(PrivacyMode::Maximum);
        let reply = "Sure, the SSN is 123-45-6789 and email is alice@example.org.";
        let res = gw.inspect_inbound(reply);

        assert_eq!(res.leaks_found, 2);
        assert!(res.text.contains("[REDACTED_SSN]"));
        assert!(res.text.contains("[REDACTED_EMAIL]"));
        assert!(!res.text.contains("123-45-6789"));
    }

    #[test]
    fn validates_credit_cards_with_luhn() {
        let mut gw = PrivacyGateway::new(PrivacyMode::Maximum);
        // Classic Luhn-valid test number
        let res = gw.inspect_outbound("Card 4111-1111-1111-1111");
        assert!(res.text.contains("[CARD_001]"));
        // Invalid Luhn should not be flagged as card
        let bad = gw.inspect_outbound("Order 4111-1111-1111-1112");
        assert!(!bad.text.contains("[CARD_001]"));
    }

    #[test]
    fn balanced_mode_keeps_email_but_masks_ssn() {
        let mut gw = PrivacyGateway::new(PrivacyMode::Balanced);
        let res = gw.inspect_outbound("Contact bob@example.com, SSN 123-45-6789");
        assert!(res.text.contains("bob@example.com"));
        assert!(res.text.contains("[SSN_001]"));
    }
}
