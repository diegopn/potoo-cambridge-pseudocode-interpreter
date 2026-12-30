use std::ops::Range;

/// A literal or comment in the source, measured in Unicode characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceRegion {
    pub range: Range<usize>,
    pub kind: SourceRegionKind,
    /// Whether the region has an explicit closing delimiter.
    pub closed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceRegionKind {
    Literal,
    Comment,
}

/// Returns source regions for presentation, including unfinished literals.
/// Cancellation returns `None`.
pub fn editor_regions(source: &str, cancelled: &dyn Fn() -> bool) -> Option<Vec<SourceRegion>> {
    let mut regions = Vec::new();
    let mut character_base = 0;
    for line in source.split_inclusive('\n') {
        if cancelled() {
            return None;
        }
        let content = line.strip_suffix('\n').unwrap_or(line);
        let (mut previous_byte, mut previous_character) = (0, 0);
        let complete =
            super::syntax::visit_line_regions(content, cancelled, |range, literal, closed| {
                let start =
                    previous_character + content[previous_byte..range.start].chars().count();
                let end = start + content[range.clone()].chars().count();
                previous_byte = range.end;
                previous_character = end;
                regions.push(SourceRegion {
                    range: character_base + start..character_base + end,
                    closed,
                    kind: if literal {
                        SourceRegionKind::Literal
                    } else {
                        SourceRegionKind::Comment
                    },
                });
            });
        if !complete {
            return None;
        }
        character_base += line.chars().count();
    }
    (!cancelled()).then_some(regions)
}
