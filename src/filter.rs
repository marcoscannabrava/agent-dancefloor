//! The Activity filter: trace types and free text.
//!
//! A query is a list of words. A word written `type:x` keeps traces whose kind
//! or tool name starts with `x`; several type words widen the match. Every other
//! word must appear in the trace's tool name, summary, or text. Case does not
//! matter.

use crate::model::{Trace, TraceKind};

const TYPE_PREFIX: &str = "type:";

/// A parsed query.
#[derive(Debug, Default)]
pub struct Filter {
    types: Vec<String>,
    words: Vec<String>,
}

impl Filter {
    pub fn parse(query: &str) -> Self {
        let mut filter = Filter::default();
        for word in query.split_whitespace() {
            let word = word.to_lowercase();
            match word.strip_prefix(TYPE_PREFIX) {
                // A bare `type:` is still being typed.
                Some("") => {}
                Some(kind) => filter.types.push(kind.to_string()),
                None => filter.words.push(word),
            }
        }
        filter
    }

    pub fn is_empty(&self) -> bool {
        self.types.is_empty() && self.words.is_empty()
    }

    pub fn matches(&self, trace: &Trace) -> bool {
        self.type_matches(trace) && self.text_matches(trace)
    }

    fn type_matches(&self, trace: &Trace) -> bool {
        if self.types.is_empty() {
            return true;
        }
        let kind = trace.kind.label();
        let name = trace.name.to_lowercase();
        self.types.iter().any(|wanted| {
            kind.starts_with(wanted.as_str())
                || (trace.kind == TraceKind::Tool && name.starts_with(wanted.as_str()))
                || (trace.is_error && "error".starts_with(wanted.as_str()))
        })
    }

    fn text_matches(&self, trace: &Trace) -> bool {
        if self.words.is_empty() {
            return true;
        }
        let haystack = format!(
            "{} {} {} {}",
            trace.name, trace.summary, trace.text, trace.result_text
        )
        .to_lowercase();
        self.words.iter().all(|word| haystack.contains(word.as_str()))
    }
}

/// Type names present, kinds first.
pub fn type_names(traces: &[Trace]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for kind in [
        TraceKind::Prompt,
        TraceKind::Thinking,
        TraceKind::Reply,
        TraceKind::Tool,
        TraceKind::Result,
    ] {
        if traces.iter().any(|trace| trace.kind == kind) {
            names.push(kind.label().to_string());
        }
    }
    if traces.iter().any(|trace| trace.is_error) {
        names.push("error".to_string());
    }
    let mut tools: Vec<String> = traces
        .iter()
        .filter(|trace| trace.kind == TraceKind::Tool && !trace.name.is_empty())
        .map(|trace| trace.name.to_lowercase())
        .collect();
    tools.sort();
    tools.dedup();
    names.extend(tools);
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Trace> {
        vec![
            Trace::text(TraceKind::Prompt, "run the tests"),
            Trace::tool("Bash", "Run the suite", "cargo test"),
            Trace::tool("Read", "", "/repo/src/app.rs"),
            Trace::text(TraceKind::Reply, "All tests pass."),
        ]
    }

    fn kept(query: &str) -> Vec<usize> {
        let filter = Filter::parse(query);
        sample()
            .iter()
            .enumerate()
            .filter(|(_, trace)| filter.matches(trace))
            .map(|(index, _)| index)
            .collect()
    }

    #[test]
    fn an_empty_query_keeps_everything() {
        assert!(Filter::parse("  type: ").is_empty());
        assert_eq!(kept(""), [0, 1, 2, 3]);
    }

    #[test]
    fn a_type_matches_the_kind_or_the_tool_name() {
        assert_eq!(kept("type:reply"), [3]);
        assert_eq!(kept("type:tool"), [1, 2]);
        assert_eq!(kept("type:BASH"), [1]);
        assert_eq!(kept("type:ba"), [1]);
        assert_eq!(kept("type:you type:read"), [0, 2]);
    }

    #[test]
    fn every_word_must_appear() {
        assert_eq!(kept("test"), [0, 1, 3]);
        assert_eq!(kept("cargo TEST"), [1]);
        assert_eq!(kept("app.rs"), [2]);
        assert_eq!(kept("type:reply cargo"), Vec::<usize>::new());
    }

    #[test]
    fn type_names_list_kinds_then_tools() {
        assert_eq!(
            type_names(&sample()),
            ["you", "reply", "tool", "bash", "read"]
        );
    }
}
