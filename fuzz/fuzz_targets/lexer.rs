#![no_main]

//! Lex arbitrary bytes. `openui-gpui-core` exposes a stateless [`tokenize`]
//! (there is no resumable lexer yet), so the chunked check is the strongest
//! available invariant: every chunk must lex in isolation, and concatenating
//! the chunks must reproduce the batch token stream with valid byte offsets.

use libfuzzer_sys::fuzz_target;
use openui_gpui_core::lex::tokenize;

/// Splits `text` at char boundaries using a deterministic LCG seed.
fn chunks(text: &str, mut seed: u64) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    while start < text.len() {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let want = 1 + (seed % 23) as usize;
        let mut end = (start + want).min(text.len());
        while end < text.len() && !text.is_char_boundary(end) {
            end += 1;
        }
        if end == start {
            end = text.len();
        }
        parts.push(&text[start..end]);
        start = end;
    }
    parts
}

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let batch = tokenize(&text);
    for token in &batch {
        assert!(
            token.start <= text.len(),
            "token offset {} past source length {}",
            token.start,
            text.len()
        );
    }

    let seed = data.iter().fold(0x9e37_79b9_u64, |state, byte| {
        state.wrapping_mul(31).wrapping_add(u64::from(*byte))
    });
    let parts = chunks(&text, seed);
    let mut joined = String::with_capacity(text.len());
    for part in &parts {
        // No chunk may panic on its own.
        let _ = tokenize(part);
        joined.push_str(part);
    }
    assert_eq!(joined, text);
    assert_eq!(tokenize(&joined), batch);
});
