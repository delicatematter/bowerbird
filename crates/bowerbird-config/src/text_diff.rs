//! A line diff of a file before and after, as a person reads a patch: `-` removed, `+`
//! added, a space for context. Config files are a few dozen lines, so a quadratic LCS is
//! cheaper than a dependency.

/// Unchanged lines kept around each change; longer unchanged runs become `@@`.
const CONTEXT: usize = 3;

pub fn text_diff(before: &str, after: &str) -> String {
    let before: Vec<&str> = before.lines().collect();
    let after: Vec<&str> = after.lines().collect();
    let lines = lcs_lines(&before, &after);
    let changed: Vec<bool> = lines.iter().map(|(mark, _)| *mark != ' ').collect();
    let mut out = String::new();
    let mut skipped = false;
    for (index, (mark, line)) in lines.iter().enumerate() {
        let start = index.saturating_sub(CONTEXT);
        let end = (index + CONTEXT + 1).min(lines.len());
        let near_change = changed
            .get(start..end)
            .is_some_and(|near| near.contains(&true));
        if !near_change {
            skipped = true;
            continue;
        }
        if skipped {
            out.push_str("@@\n");
            skipped = false;
        }
        out.push(*mark);
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn lcs_lines<'a>(before: &[&'a str], after: &[&'a str]) -> Vec<(char, &'a str)> {
    // common[i][j]: the longest common subsequence of before[i..] and after[j..].
    let mut common = vec![vec![0usize; after.len() + 1]; before.len() + 1];
    for i in (0..before.len()).rev() {
        for j in (0..after.len()).rev() {
            common[i][j] = if before[i] == after[j] {
                common[i + 1][j + 1] + 1
            } else {
                common[i + 1][j].max(common[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut lines = Vec::new();
    while i < before.len() || j < after.len() {
        if i < before.len() && j < after.len() && before[i] == after[j] {
            lines.push((' ', before[i]));
            i += 1;
            j += 1;
        } else if i < before.len() && (j == after.len() || common[i + 1][j] >= common[i][j + 1]) {
            // Removals first on a tie, as patches read.
            lines.push(('-', before[i]));
            i += 1;
        } else {
            lines.push(('+', after[j]));
            j += 1;
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_changed_lines_with_context() {
        let before = "a\nb\nc\nd\ne\nf\ng\nh\ni\n";
        let after = "a\nb\nc\nd\ne\nf\ng\nH\ni\nj\n";
        assert_eq!(text_diff(before, after), "@@\n e\n f\n g\n-h\n+H\n i\n+j\n");
    }

    #[test]
    fn create_and_delete_are_all_one_sign() {
        assert_eq!(text_diff("", "a: 1\n"), "+a: 1\n");
        assert_eq!(text_diff("a: 1\n", ""), "-a: 1\n");
        assert_eq!(text_diff("a: 1\n", "a: 1\n"), "");
    }
}
