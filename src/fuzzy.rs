#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Match {
    pub index: usize,
    pub score: i64,
}

fn score(query: &[char], candidate: &str) -> Option<i64> {
    if query.is_empty() {
        return Some(0);
    }

    let mut query_index = 0;
    let mut total = 0_i64;
    let mut previous = None;
    let mut boundary = true;

    for (index, original) in candidate.chars().enumerate() {
        let start = query_index;
        for lower in original.to_lowercase() {
            if query.get(query_index) == Some(&lower) {
                query_index += 1;
            }
        }
        if query_index != start {
            total += 10 + if boundary { 9 } else { 0 };
            if let Some(previous_index) = previous {
                if index == previous_index + 1 {
                    total += 14;
                } else {
                    total -= (index - previous_index - 1) as i64;
                }
            } else {
                total -= (index as i64).min(20);
            }
            previous = Some(index);
            if query_index == query.len() {
                return Some(total);
            }
        }
        boundary = !original.is_alphanumeric();
    }

    None
}

pub fn matches(query: &str, candidates: &[String], no_sort: bool) -> Vec<Match> {
    let query: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    let mut found: Vec<Match> = candidates
        .iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            score(&query, candidate).map(|score| Match { index, score })
        })
        .collect();
    if !no_sort {
        found.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.index.cmp(&b.index)));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_letters_with_multi_character_lowercase() {
        let candidates = ["İstanbul", "i\u{307}stanbul", "Istanbul"].map(str::to_owned);
        let results = matches("İst", &candidates, true);
        assert_eq!(
            results.iter().map(|item| item.index).collect::<Vec<_>>(),
            [0, 1]
        );
        assert!(!matches("i", &candidates[..1], false).is_empty());
    }

    #[test]
    fn keeps_ascii_scoring_and_no_sort() {
        let candidates = ["a--b", "AB", "ab", "a"].map(str::to_owned);
        assert_eq!(
            matches("ab", &candidates, false),
            [
                Match {
                    index: 1,
                    score: 43
                },
                Match {
                    index: 2,
                    score: 43
                },
                Match {
                    index: 0,
                    score: 36
                },
            ]
        );
        assert_eq!(matches("ab", &candidates, true)[0].index, 0);
    }
}
