use gpui::{App, Entity};
use gpui_kit::component::{
    ActiveTheme,
    input::{EditorState, GutterDecoration, GutterDecorationCollection},
};
use similar::{DiffTag, TextDiff};
use std::{ops::Range, time::Duration};

const DIFF_TIMEOUT: Duration = Duration::from_millis(20);

#[derive(Default)]
pub struct Changes {
    baseline: Option<String>,
    pub hunks: Vec<LineChange>,
    marks: GutterDecorationCollection,
}

impl Changes {
    pub fn new(baseline: Option<String>, editor: &Entity<EditorState>, cx: &mut App) -> Self {
        let marks = if baseline.is_some() {
            editor.update(cx, |state, cx| {
                state.create_gutter_decorations_collection(Vec::new(), cx)
            })
        } else {
            GutterDecorationCollection::default()
        };
        let mut changes = Self {
            baseline,
            marks,
            hunks: Vec::new(),
        };
        let text = editor.read(cx).value();
        changes.update(&text, cx);
        changes
    }

    pub fn update(&mut self, text: &str, cx: &mut App) {
        self.hunks = self
            .baseline
            .as_deref()
            .map(|baseline| line_changes(baseline, text))
            .unwrap_or_default();
        self.recolor(cx);
    }

    pub fn recolor(&self, cx: &mut App) {
        let marks = self
            .hunks
            .iter()
            .filter_map(|change| {
                let color = match change.kind {
                    DiffTag::Insert => cx.theme().success,
                    DiffTag::Replace => cx.theme().info,
                    DiffTag::Delete => cx.theme().danger,
                    DiffTag::Equal => return None,
                };
                Some(GutterDecoration::new(change.range.clone()).with_color(color))
            })
            .collect();
        self.marks.set(marks, cx);
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct LineChange {
    pub range: Range<usize>,
    pub kind: DiffTag,
}

pub fn line_changes(baseline: &str, text: &str) -> Vec<LineChange> {
    let diff = TextDiff::configure()
        .timeout(DIFF_TIMEOUT)
        .diff_lines(baseline, text);
    let mut offsets = vec![0];
    let mut offset = 0;
    for line in diff.new_slices() {
        offset += line.len();
        offsets.push(offset);
    }
    diff.ops()
        .iter()
        .filter(|op| op.tag() != DiffTag::Equal)
        .map(|op| {
            let lines = op.new_range();
            LineChange {
                range: offsets[lines.start]..offsets[lines.end],
                kind: op.tag(),
            }
        })
        .collect()
}
