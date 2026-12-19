use std::fs;

pub fn value_in<'a>(cmdline: &'a str, key: &str) -> Option<&'a str> {
    cmdline
        .split_whitespace()
        .filter_map(|arg| arg.strip_prefix(key)?.strip_prefix('='))
        .next_back()
}

pub fn value(key: &str) -> Option<String> {
    let text = fs::read_to_string("/proc/cmdline").ok()?;
    value_in(&text, key).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_value_of_a_repeated_key_wins() {
        let line = "ro quiet miop.slot=a miop.trial_wait=30 miop.slot=b\n";
        assert_eq!(value_in(line, "miop.slot"), Some("b"));
        assert_eq!(value_in(line, "miop.trial_wait"), Some("30"));
        assert_eq!(value_in(line, "miop.other"), None);
    }

    #[test]
    fn a_key_needs_an_equals_sign_and_an_exact_name() {
        assert_eq!(value_in("miop.slotx=1 miop.slot", "miop.slot"), None);
        assert_eq!(value_in("miop.slot=", "miop.slot"), Some(""));
    }
}
