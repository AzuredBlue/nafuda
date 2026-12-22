//! How alike two texts are spelled.

/// Twice the characters in matching runs over the length of both, from 0 to 1: the longest run
/// they share, then the longest on each side of it, and so on. The same measure as `ratio` of
/// Python's `difflib.SequenceMatcher`.
pub(crate) fn ratio(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    2.0 * matching(&a, &b) as f64 / (a.len() + b.len()) as f64
}

fn matching(a: &[char], b: &[char]) -> usize {
    let (mut start_a, mut start_b, mut longest) = (0, 0, 0);
    // The length of the run that ends at each character of `b` and the current one of `a`
    let mut runs = vec![0; b.len() + 1];
    for (i, own) in a.iter().enumerate() {
        for (j, other) in b.iter().enumerate().rev() {
            runs[j + 1] = if own == other { runs[j] + 1 } else { 0 };
        }
        for (j, &run) in runs.iter().enumerate() {
            if run > longest {
                (start_a, start_b, longest) = (i + 1 - run, j - run, run);
            }
        }
    }
    if longest == 0 {
        return 0;
    }
    longest
        + matching(&a[..start_a], &b[..start_b])
        + matching(&a[start_a + longest..], &b[start_b + longest..])
}

#[cfg(test)]
mod tests {
    use super::ratio;

    #[test]
    fn ratio_is_that_of_difflib() {
        for (a, b, expected) in [
            ("", "", 1.0),
            ("abc", "", 0.0),
            ("abcd", "bcde", 0.75),
            ("haisettei", "haisetei", 0.941_176),
            ("kyoujinnohoshi", "kyojinnohoshi", 0.962_963),
            ("sasakitopchan", "sasakitopiichan", 0.928_571),
            (
                "private thread currentthread",
                "private volatile thread currentthread",
                0.861_538,
            ),
        ] {
            assert!(
                (ratio(a, b) - expected).abs() < 1e-5,
                "{a} {b} {}",
                ratio(a, b)
            );
        }
    }
}
