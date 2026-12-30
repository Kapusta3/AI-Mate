use regex::Regex;
use std::sync::LazyLock;

/// Keep Markdown state across arbitrary provider deltas (including split fences).
#[derive(Default)]
pub(super) struct Phrases {
    pending: String,
    ticks: usize,
    code: usize,
    first_sent: bool,
    word: String,
    action: bool,
    stars: usize,
}

impl Phrases {
    pub fn push(&mut self, delta: &str, mut emit: impl FnMut(String)) {
        for c in delta.chars() {
            if c == '`' {
                self.ticks += 1;
                continue;
            }
            if self.ticks > 0 {
                if self.code == 0 {
                    self.word_end(&mut emit);
                    self.code = self.ticks;
                } else if self.ticks >= self.code {
                    self.code = 0;
                }
                self.ticks = 0;
            }
            if self.code != 0 {
                continue;
            }
            if c == '*' {
                self.stars += 1;
                continue;
            }
            if self.stars == 1 && (self.action || !c.is_whitespace()) {
                self.action = !self.action;
            }
            self.stars = 0;
            if self.action && c != '\n' {
                continue;
            }
            if c.is_whitespace() {
                self.word_end(&mut emit);
                if c == '\n' {
                    self.action = false;
                    self.flush(&mut emit);
                }
            } else {
                self.word.push(c);
                if matches!(c, '!' | '?' | '…') && !self.word.contains("://") {
                    self.word_end(&mut emit);
                } else if self.word.chars().count() >= 200 {
                    self.word_end(&mut emit);
                }
            }
        }
        // Start on a sentence-ending delta without waiting for a slow next token.
        if self.word.ends_with('.')
            && !self.word.contains("://")
            && !self
                .word
                .trim_end_matches('.')
                .ends_with(|c: char| c.is_ascii_digit())
            && !abbreviation(&self.word)
        {
            self.word_end(&mut emit);
        }
    }

    fn word_end(&mut self, emit: &mut impl FnMut(String)) {
        if self.word.is_empty() {
            return;
        }
        static URL: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)(?:https?://|www\.)\S+").unwrap());
        let word = URL
            .replace_all(&self.word, "")
            .replace(['#', '_', '[', ']', '|', '>', '<', '~'], " ");
        self.word.clear();
        let word = word.trim().trim_end_matches('(');
        if word.is_empty() {
            return;
        }
        let length = self.pending.chars().count();
        if length + word.chars().count() > 220 {
            self.flush(emit)
        }
        if !self.pending.is_empty() {
            self.pending.push(' ')
        }
        self.pending.push_str(word);
        let strong =
            word.ends_with(['!', '?', '…']) || (word.ends_with('.') && !abbreviation(word));
        let pause =
            word.ends_with([',', ':', ';', '—']) && length >= if self.first_sent { 55 } else { 12 };
        if strong || pause || length >= if self.first_sent { 160 } else { 48 } {
            self.flush(emit)
        }
    }

    fn flush(&mut self, emit: &mut impl FnMut(String)) {
        let line = std::mem::take(&mut self.pending);
        if line.chars().any(char::is_alphanumeric) {
            self.first_sent = true;
            emit(line);
        }
    }

    pub fn finish(mut self, mut emit: impl FnMut(String)) {
        self.word_end(&mut emit);
        self.flush(&mut emit);
    }
}

fn abbreviation(word: &str) -> bool {
    matches!(
        word.to_lowercase().as_str(),
        "т." | "е."
            | "г."
            | "т.е."
            | "т.д."
            | "др."
            | "ул."
            | "им."
            | "т.п."
            | "руб."
            | "см."
            | "рис."
            | "т.к."
    ) || (word.chars().count() == 2 && word.starts_with(char::is_uppercase))
}

#[test]
fn streaming() {
    let mut p = Phrases::default();
    let mut lines = vec![];
    p.push("При", |s| lines.push(s));
    assert!(lines.is_empty());
    p.push("вет! **Начнём** с 3.", |s| lines.push(s));
    assert_eq!(lines, ["Привет!"]);
    p.push("14 и т.е. примера. *улыбнулась* ``", |s| lines.push(s));
    p.push(
        "`rust\nhidden!\n```\nhttps://ex.org/test?q=1\nКонец",
        |s| lines.push(s),
    );
    p.finish(|s| lines.push(s));
    assert_eq!(lines, ["Привет!", "Начнём с 3.14 и т.е. примера.", "Конец"]);
}
