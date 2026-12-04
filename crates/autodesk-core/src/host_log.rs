//! The host's log budget for a plugin: SolidCraft refuses one `log` message over 1 KiB and all
//! the messages of one call together over 64 KiB, and ends the import with `log size`
//! (`docs/WORKING-NOTES.md`). Every line a plugin logs goes through a [`Logger`] first.

/// One log message, in bytes of UTF-8.
pub const MAX_MESSAGE_BYTES: usize = 1024;
/// All the messages of one call together, in bytes.
pub const MAX_TOTAL_BYTES: usize = 64 * 1024;

const GAP: &str = " ... ";

/// The text as one line the host takes: control characters become spaces, and a line over
/// [`MAX_MESSAGE_BYTES`] is cut in the middle (a third from its start, the rest from its end)
/// so that both what it says first and the numbers a summary ends with stay.
pub fn fit_message(text: &str) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if clean.len() <= MAX_MESSAGE_BYTES {
        return clean;
    }
    let keep = MAX_MESSAGE_BYTES - GAP.len();
    let mut head = keep / 3;
    while !clean.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = clean.len() - (keep - keep / 3);
    while !clean.is_char_boundary(tail) {
        tail += 1;
    }
    format!("{}{GAP}{}", &clean[..head], &clean[tail..])
}

/// The lines of one import, kept inside the host's budget.
#[derive(Debug, Default)]
pub struct Logger {
    used: usize,
}

impl Logger {
    /// The line to send to the host, or none when [`MAX_TOTAL_BYTES`] would be passed.
    pub fn line(&mut self, text: &str) -> Option<String> {
        let line = fit_message(text);
        if line.trim().is_empty() || self.used + line.len() > MAX_TOTAL_BYTES {
            return None;
        }
        self.used += line.len();
        Some(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_line_stays_as_it_is() {
        assert_eq!(fit_message("a\nb"), "a b");
        assert_eq!(fit_message("fine"), "fine");
    }

    #[test]
    fn a_long_line_fits_and_keeps_its_numbers() {
        let differences = "volume 12345.678 mm3 (+0.0123%), area 4567.89 mm2 (-0.456%)";
        let words = format!(
            "the rebuilt history differs from the stored solid ({})",
            (0..60)
                .map(|i| format!("body {i} moved by {i}.5 mm"))
                .collect::<Vec<_>>()
                .join(", ")
                + ", "
                + differences
        );
        let line = format!("Inventor 2024 (verified): 80 steps, 27 losses; {words}");
        assert!(line.len() > MAX_MESSAGE_BYTES);
        let fitted = fit_message(&line);
        assert!(fitted.len() <= MAX_MESSAGE_BYTES);
        // the start says what it is; the numbers of the end are whole
        assert!(fitted.starts_with("Inventor 2024 (verified): 80 steps, 27 losses;"));
        assert!(fitted.ends_with(&format!("{differences})")), "{fitted}");
        assert!(fitted.contains(GAP.trim()));
    }

    #[test]
    fn a_cut_never_splits_a_character() {
        let fitted = fit_message(&"é".repeat(2000));
        assert!(fitted.len() <= MAX_MESSAGE_BYTES);
        assert!(fitted.contains(GAP));
    }

    #[test]
    fn the_total_stays_within_the_host_s_budget() {
        let mut log = Logger::default();
        let mut sent = 0;
        while let Some(line) = log.line(&"x".repeat(5000)) {
            assert!(line.len() <= MAX_MESSAGE_BYTES);
            sent += line.len();
        }
        assert!(sent <= MAX_TOTAL_BYTES && sent > MAX_TOTAL_BYTES - MAX_MESSAGE_BYTES);
    }
}
