//! rustguard — Two-way Personal Data Firewall for local & external AI traffic.
//!
//! Zero external dependencies. What a rule cannot recognise, such as a person's
//! name, comes from a finder that the program using this crate brings along.
//! - Outbound: detect PII, replace with typed tokens (`[EMAIL_001]`, etc.),
//!   hard-block credentials/secrets in strict modes, and emit raw-secret-free audit events.
//! - Inbound: detect unexpected PII echoes, leaked secrets, and unauthorized token reuse.
//!
//! The Rust policy engine—never an AI model—always has final authority.

pub mod graph;
pub mod proxy;
pub mod vault_file;

use std::collections::HashMap;

use graph::PersonalDataGraph;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    Email,
    Phone,
    Ssn,
    Passport,
    CreditCard,
    BankAccount,
    BirthDate,
    Address,
    Person,
    Place,
    Organisation,
    /// A word the person chose to keep private.
    Own,
    /// Passwords, keys and tokens. Never replaced, always refused.
    ApiKey,
}

impl Category {
    /// Every kind that can be hidden, with the name the settings use.
    pub const HIDEABLE: [(Category, &'static str); 11] = [
        (Category::Email, "email"),
        (Category::Phone, "phone"),
        (Category::Address, "address"),
        (Category::BirthDate, "birth_date"),
        (Category::Ssn, "ssn"),
        (Category::Passport, "passport"),
        (Category::CreditCard, "card"),
        (Category::BankAccount, "bank_account"),
        (Category::Person, "person"),
        (Category::Place, "place"),
        (Category::Organisation, "organisation"),
    ];

    /// Together with one of these, a name says a lot about someone.
    fn identifies_strongly(self) -> bool {
        matches!(self, Self::Ssn | Self::Passport | Self::CreditCard | Self::BankAccount)
    }

    pub fn prefix(self) -> &'static str {
        match self {
            Category::Email => "EMAIL",
            Category::Phone => "PHONE",
            Category::Ssn => "SSN",
            Category::Passport => "PASSPORT",
            Category::CreditCard => "CARD",
            Category::BankAccount => "ACCOUNT",
            Category::BirthDate => "BIRTHDATE",
            Category::Address => "ADDRESS",
            Category::Person => "PERSON",
            Category::Place => "PLACE",
            Category::Organisation => "ORGANISATION",
            Category::Own => "PRIVATE",
            Category::ApiKey => "SECRET",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacyMode {
    /// Hide everything that is found, also names, places and organisations.
    Maximum,
    /// Hide contact details and numbers. Names stay, because questions about people
    /// and places make no sense without them, unless an identity or account number
    /// is in the same text.
    Balanced,
    /// Hide the kinds the person ticked.
    Custom,
}

/// What to hide. Passwords and keys are refused whatever this says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    pub mode: PrivacyMode,
    /// The kinds for `Custom`.
    pub hidden: Vec<Category>,
    /// Words the person never wants to pass on, in any mode.
    pub words: Vec<String>,
}

impl Rules {
    pub fn new(mode: PrivacyMode) -> Self {
        Self { mode, hidden: Vec::new(), words: Vec::new() }
    }

    fn hides(&self, category: Category) -> bool {
        use Category::*;
        match (category, self.mode) {
            (Own | ApiKey, _) | (_, PrivacyMode::Maximum) => true,
            (Person | Place | Organisation, PrivacyMode::Balanced) => false,
            (_, PrivacyMode::Balanced) => true,
            (_, PrivacyMode::Custom) => self.hidden.contains(&category),
        }
    }
}

/// A piece of the text: where it starts and ends, and what it is.
pub type Span = (usize, usize, Category);
/// Finds what no rule can, such as names.
pub type Finder = Box<dyn FnMut(&str) -> Vec<Span> + Send>;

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

    /// Every replacement, to keep them for another day.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.token_to_value.iter().map(|(token, raw)| (token.as_str(), raw.as_str()))
    }

    /// Puts back a replacement from `entries`. Unknown kinds are left out.
    pub fn remember(&mut self, token: &str, raw: &str) {
        let Some((prefix, number)) = token.trim_matches(['[', ']']).rsplit_once('_') else { return };
        let category = Category::HIDEABLE
            .iter()
            .map(|(category, _)| *category)
            .chain([Category::Own])
            .find(|category| category.prefix() == prefix);
        let (Some(category), Ok(number)) = (category, number.parse::<u32>()) else { return };
        let counter = self.counters.entry(category).or_insert(0);
        *counter = (*counter).max(number);
        self.value_to_token.insert((category, raw.to_string()), token.to_string());
        self.token_to_value.insert(token.to_string(), raw.to_string());
    }

    pub fn len(&self) -> usize {
        self.token_to_value.len()
    }

    pub fn is_empty(&self) -> bool {
        self.token_to_value.is_empty()
    }
}

pub struct PrivacyGateway {
    pub rules: Rules,
    vault: TokenVault,
    graph: PersonalDataGraph,
    finder: Option<Finder>,
    audit_log: Vec<AuditEvent>,
}

impl PrivacyGateway {
    pub fn new(mode: PrivacyMode) -> Self {
        Self {
            rules: Rules::new(mode),
            vault: TokenVault::new(),
            graph: PersonalDataGraph::new(),
            finder: None,
            audit_log: Vec::new(),
        }
    }

    pub fn with_finder(mut self, finder: Finder) -> Self {
        self.finder = Some(finder);
        self
    }

    pub fn audit_log(&self) -> &[AuditEvent] {
        &self.audit_log
    }

    /// Hands over what happened since the last call, for the log on disk.
    pub fn take_audit_log(&mut self) -> Vec<AuditEvent> {
        std::mem::take(&mut self.audit_log)
    }

    pub fn vault(&self) -> &TokenVault {
        &self.vault
    }

    pub fn vault_mut(&mut self) -> &mut TokenVault {
        &mut self.vault
    }

    fn detect(&mut self, text: &str) -> Vec<Span> {
        let mut found = find_words(text, &self.rules.words);
        // Names come last: what a rule recognised is certain, a name is a guess.
        found.extend(detect_all(text));
        if let Some(finder) = &mut self.finder {
            let certain = found.len();
            for span in finder(text) {
                if found[..certain].iter().all(|other| span.1 <= other.0 || other.1 <= span.0) {
                    found.push(span);
                }
            }
        }
        found.sort_by_key(|&(start, end, _)| (start, std::cmp::Reverse(end)));
        found
    }

    pub fn inspect_outbound(&mut self, input: &str) -> OutboundResult {
        let spans = self.detect(input);
        let near_a_number = spans.iter().any(|(_, _, category)| category.identifies_strongly());
        let mut out = String::with_capacity(input.len());
        let mut events = Vec::new();
        let mut blocked = false;
        let mut cursor = 0;
        let mut people = Vec::new();
        let mut numbers = Vec::new();

        for (start, end, cat) in spans {
            if start < cursor {
                continue;
            }
            out.push_str(&input[cursor..start]);
            cursor = end;
            let raw = &input[start..end];

            if cat == Category::ApiKey {
                blocked = true;
                events.push(AuditEvent { direction: "outbound", category: cat, token: None, action: Action::Blocked });
                out.push_str("[BLOCKED_SECRET]");
                continue;
            }
            let hide = self.rules.hides(cat)
                || cat == Category::Person
                    && self.rules.mode == PrivacyMode::Balanced
                    && (near_a_number || self.is_linked_to_a_number(raw));
            if !hide {
                out.push_str(raw);
                continue;
            }
            let token = self.vault.tokenize(cat, raw);
            out.push_str(&token);
            if cat == Category::Person {
                people.push(token.clone());
            } else if cat.identifies_strongly() {
                numbers.push(token.clone());
            }
            events.push(AuditEvent { direction: "outbound", category: cat, token: Some(token), action: Action::Masked });
        }
        out.push_str(&input[cursor..]);
        for person in &people {
            for number in &numbers {
                self.graph.link(person, number);
            }
        }
        self.audit_log.extend(events.iter().cloned());

        OutboundResult { text: out, blocked, events }
    }

    /// Whether an identity or account number of this person came up before.
    fn is_linked_to_a_number(&self, person: &str) -> bool {
        self.vault
            .value_to_token
            .get(&(Category::Person, person.to_string()))
            .is_some_and(|token| !self.graph.related(token).is_empty())
    }

    /// Looks for private details in an answer that nobody gave to the model.
    pub fn inspect_inbound(&mut self, response: &str) -> InboundResult {
        let spans = detect_all(response);
        let mut out = String::with_capacity(response.len());
        let mut events = Vec::new();
        let mut cursor = 0;

        for (start, end, cat) in spans {
            // A kind that is not hidden may simply be repeated from the question.
            if start < cursor || !self.rules.hides(cat) {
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
fn detect_all(text: &str) -> Vec<Span> {
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut found = Vec::new();

    // 1. Keys, tokens and passwords
    found.extend(find_secrets(text));
    found.extend(find_accounts(text));
    found.extend(find_addresses(text));
    found.extend(find_birth_dates(text));

    let mut i;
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

/// Where every word of the text starts and ends, without punctuation around it.
fn words(text: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut start = None;
    for (at, character) in text.char_indices().chain([(text.len(), ' ')]) {
        match (character.is_alphanumeric(), start) {
            (true, None) => start = Some(at),
            (false, Some(begin)) => {
                found.push((begin, at));
                start = None;
            }
            _ => {}
        }
    }
    found
}

/// The person's own words, whatever their capitals.
fn find_words(text: &str, own: &[String]) -> Vec<Span> {
    let words = words(text);
    let mut found = Vec::new();
    for phrase in own.iter().map(|phrase| phrase.trim().to_lowercase()).filter(|phrase| !phrase.is_empty()) {
        let length = phrase.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).count();
        if length == 0 {
            continue;
        }
        for some in words.windows(length) {
            let (start, end) = (some[0].0, some[length - 1].1);
            if text[start..end].to_lowercase() == phrase {
                found.push((start, end, Category::Own));
            }
        }
    }
    found
}

fn find_secrets(text: &str) -> Vec<Span> {
    const PREFIXES: [&str; 13] = [
        "sk-", "sk_live_", "ghp_", "gho_", "ghs_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "AKIA", "AIza", "hf_", "eyJ",
    ];
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    for prefix in PREFIXES {
        for (start, _) in text.match_indices(prefix) {
            let is_token = |b: u8| is_key_char(b) || prefix == "eyJ" && b == b'.';
            let length = bytes[start..].iter().take_while(|b| is_token(**b)).count();
            if is_boundary_before(bytes, start) && length >= prefix.len() + 12 {
                found.push((start, start + length, Category::ApiKey));
            }
        }
    }
    for (start, _) in text.match_indices("-----BEGIN ") {
        let first_line = text[start..].lines().next().unwrap_or_default();
        if first_line.contains("PRIVATE KEY") {
            // Without its end, everything that follows may belong to the key.
            let end = text[start..].find("-----END ").map_or(text.len(), |end| {
                let end = start + end;
                text[end..].find('\n').map_or(text.len(), |line| end + line)
            });
            found.push((start, end, Category::ApiKey));
        }
    }
    // "password: x7!kk" and "my password is x7!kk", but not "the password is wrong".
    let lower = text.to_ascii_lowercase();
    for keyword in ["password", "passcode", "passwort", "passphrase"] {
        for (at, _) in lower.match_indices(keyword) {
            let rest = &text[at + keyword.len()..];
            let value = rest.trim_start_matches([' ', ':', '=', '"', '\'']);
            let value = value.strip_prefix("is ").unwrap_or(value).trim_start_matches([' ', ':', '"', '\'']);
            let said = rest.len() - value.len() > 1 || rest.starts_with([':', '=']);
            let end = value.find(char::is_whitespace).unwrap_or(value.len());
            let secret = value[..end].trim_end_matches(['.', ',', '"', '\'', ')']);
            let odd = secret.chars().any(|c| !c.is_alphabetic() && !"-'’.".contains(c));
            if said && secret.chars().count() >= 6 && odd && !secret.starts_with('[') {
                let start = text.len() - value.len();
                found.push((start, start + secret.len(), Category::ApiKey));
            }
        }
    }
    found
}

/// International bank account numbers, with their check digits.
fn find_accounts(text: &str) -> Vec<Span> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while at + 15 <= bytes.len() {
        let starts = is_boundary_before(bytes, at)
            && bytes[at..at + 2].iter().all(u8::is_ascii_uppercase)
            && bytes[at + 2..at + 4].iter().all(u8::is_ascii_digit);
        if starts {
            let mut compact = Vec::new();
            let mut longest = None;
            for (offset, byte) in bytes[at..].iter().enumerate() {
                match byte {
                    b' ' if offset >= 4 && bytes[at + offset - 1] != b' ' => {}
                    byte if byte.is_ascii_uppercase() || byte.is_ascii_digit() => compact.push(*byte),
                    _ => break,
                }
                if compact.len() > 34 {
                    break;
                }
                let end = at + offset + 1;
                if compact.len() >= 15 && is_boundary_after(bytes, end) && iban_ok(&compact) {
                    longest = Some(end);
                }
            }
            if let Some(end) = longest {
                found.push((at, end, Category::BankAccount));
                at = end;
                continue;
            }
        }
        at += 1;
    }
    found
}

fn iban_ok(compact: &[u8]) -> bool {
    let rest = compact[4..].iter().chain(&compact[..4]).fold(0u32, |rest, byte| match byte {
        b'0'..=b'9' => (rest * 10 + u32::from(byte - b'0')) % 97,
        _ => (rest * 100 + u32::from(byte - b'A') + 10) % 97,
    });
    rest == 1
}

/// "221B Baker Street", "12, 4th Cross Road" and "Hauptstraße 5".
fn find_addresses(text: &str) -> Vec<Span> {
    const AFTER_NUMBER: [&str; 24] = [
        "street", "st", "road", "rd", "avenue", "ave", "lane", "ln", "drive", "boulevard", "blvd", "court", "square",
        "terrace", "highway", "parkway", "nagar", "marg", "colony", "layout", "rue", "via", "calle", "crescent",
    ];
    const BEFORE_NUMBER: [&str; 5] = ["straße", "strasse", "gasse", "allee", "platz"];
    let words = words(text);
    let word = |at: usize| &text[words[at].0..words[at].1];
    let is_number = |word: &str| {
        word.len() <= 6 && word.starts_with(|c: char| c.is_ascii_digit()) && word.chars().skip(1).all(char::is_alphanumeric)
    };
    let mut found = Vec::new();
    for at in 0..words.len() {
        let lower = word(at).to_lowercase();
        if at + 1 < words.len()
            && BEFORE_NUMBER.iter().any(|ending| lower.ends_with(ending))
            && is_number(word(at + 1))
            && words[at + 1].0 - words[at].1 <= 2
        {
            found.push((words[at].0, words[at + 1].1, Category::Address));
        }
        if !is_number(word(at)) {
            continue;
        }
        for length in 2..=5 {
            let Some(end) = words.get(at + length) else { break };
            let between = &text[words[at].0..end.1];
            let named = (at + 1..=at + length).all(|word_at| {
                word(word_at).starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit())
            });
            if between.contains(['.', '\n', ';', '!', '?', ':']) || !named {
                break;
            }
            if AFTER_NUMBER.contains(&word(at + length).to_lowercase().as_str()) {
                found.push((words[at].0, end.1, Category::Address));
                break;
            }
        }
    }
    found
}

/// A date right after words such as "born on" or "date of birth".
fn find_birth_dates(text: &str) -> Vec<Span> {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let lower = text.to_ascii_lowercase();
    let mut found = Vec::new();
    for keyword in ["born on", "born", "date of birth", "birthday is", "birth date", "dob"] {
        for (at, _) in lower.match_indices(keyword) {
            let after = at + keyword.len();
            if !is_boundary_before(text.as_bytes(), at) || !is_boundary_after(text.as_bytes(), after) {
                continue;
            }
            let gap = text[after..].len() - text[after..].trim_start_matches([' ', ':', '-']).len();
            let start = after + gap;
            // "12 March 1990", "3rd of May", "12/03/1990"
            let mut end = start;
            let mut numbers = 0;
            let mut months = 0;
            for (from, to) in words(&text[start..]).into_iter().take(4) {
                let word = lower[start + from..start + to].to_string();
                let digits = word.chars().take_while(char::is_ascii_digit).count();
                if digits > 0 && ["", "st", "nd", "rd", "th"].contains(&&word[digits..]) {
                    numbers += 1;
                } else if MONTHS.iter().any(|month| word.starts_with(month)) {
                    months += 1;
                } else if word != "of" {
                    break;
                }
                end = start + to;
            }
            // "born 1990" is no secret.
            if numbers + months >= 2 {
                found.push((start, end, Category::BirthDate));
            }
        }
    }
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
    fn finds_accounts_addresses_and_birth_dates() {
        let mut gw = PrivacyGateway::new(PrivacyMode::Balanced);
        for (text, hidden) in [
            ("Pay DE89 3704 0044 0532 0130 00 today", "Pay [ACCOUNT_001] today"),
            ("Pay GB82WEST12345698765432.", "Pay [ACCOUNT_002]."),
            ("I live at 221B Baker Street, London", "I live at [ADDRESS_001], London"),
            ("Send it to 12, 4th Cross Road please", "Send it to [ADDRESS_002] please"),
            ("Sie wohnt Hauptstraße 5 in Köln", "Sie wohnt [ADDRESS_003] in Köln"),
            ("I was born on 12 March 1990.", "I was born on [BIRTHDATE_001]."),
            ("DOB: 12/03/1990", "DOB: [BIRTHDATE_002]"),
        ] {
            assert_eq!(gw.inspect_outbound(text).text, hidden);
        }
        for text in ["GB83WEST12345698765432", "I bought 3 Apples on the street", "born 1990", "5 people live in this road"] {
            assert_eq!(gw.inspect_outbound(text).text, text);
        }
    }

    #[test]
    fn refuses_passwords_and_keys_of_many_kinds() {
        let mut gw = PrivacyGateway::new(PrivacyMode::Balanced);
        for text in [
            "my password is hunter2!",
            "Password: Tr0ub4dor&3, thanks",
            "-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----",
            "token eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.abc",
            "github_pat_0000000000000000",
        ] {
            let result = gw.inspect_outbound(text);
            assert!(result.blocked, "{text}");
            for secret in ["hunter2", "Tr0ub", "abc", "0000"] {
                assert!(!result.text.contains(secret), "{}", result.text);
            }
        }
        for text in ["The password is wrong", "I forgot my password. What now?", "password manager for 2 people", "reset password 123"] {
            assert!(!gw.inspect_outbound(text).blocked, "{text}");
        }
    }

    /// Stands in for the model that finds names.
    fn finds_anna(text: &str) -> Vec<Span> {
        text.match_indices("Anna").map(|(at, name)| (at, at + name.len(), Category::Person)).collect()
    }

    #[test]
    fn names_stay_until_a_number_makes_them_sensitive() {
        let mut gw = PrivacyGateway::new(PrivacyMode::Balanced).with_finder(Box::new(finds_anna));
        assert_eq!(gw.inspect_outbound("Write to Anna").text, "Write to Anna");
        assert_eq!(gw.inspect_outbound("Anna, SSN 123-45-6789").text, "[PERSON_001], SSN [SSN_001]");
        // From now on her name leads to the number.
        assert_eq!(gw.inspect_outbound("Write to Anna").text, "Write to [PERSON_001]");

        let mut gw = PrivacyGateway::new(PrivacyMode::Maximum).with_finder(Box::new(finds_anna));
        assert_eq!(gw.inspect_outbound("Anna anna@Anna.org").text, "[PERSON_001] [EMAIL_001]");
    }

    #[test]
    fn hides_the_kinds_and_words_the_person_chose() {
        let mut gw = PrivacyGateway::new(PrivacyMode::Custom);
        gw.rules.hidden = vec![Category::Phone];
        gw.rules.words = vec!["Project Falcon".into(), " ".into()];
        let result = gw.inspect_outbound("project falcon, a@example.com, 9876543210");
        assert_eq!(result.text, "[PRIVATE_001], a@example.com, [PHONE_001]");
        assert!(gw.inspect_outbound("sk-testFAKEKEY0000111122223333").blocked);
    }

    #[test]
    fn remembers_replacements() {
        let mut first = TokenVault::new();
        let token = first.tokenize(Category::Email, "a@example.com");
        let mut second = TokenVault::new();
        for (token, raw) in first.entries() {
            second.remember(token, raw);
        }
        second.remember("[NONSENSE]", "x");
        assert_eq!(second.tokenize(Category::Email, "a@example.com"), token);
        assert_eq!(second.tokenize(Category::Email, "b@example.com"), "[EMAIL_002]");
    }
}
