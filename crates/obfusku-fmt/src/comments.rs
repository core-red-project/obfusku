//! Placing comments back where they belonged.
//!
//! The lexer sets comments aside as trivia and the surface AST has no slot for
//! them, so the formatter re-attaches each one by *position* in the original
//! source. The anchors are what the canonical layout puts on lines of its own:
//! declarations, local bindings and match arms.
//!
//! - a comment before an anchor stays before it, at its indentation;
//! - a comment on the same line after an anchor stays on that line;
//! - a comment anywhere else inside an anchor moves to just above it (the
//!   canonical layout may put the surrounding text on different lines, so
//!   "where inside" has no stable meaning);
//! - a blank line before a declaration, or before its leading comments, is
//!   kept as exactly one blank line.

use crate::glyph::END_OF_MODULE;
use crate::printer::Printer;
use obfusku_syntax::ast::Module;
use obfusku_syntax::lexer::Comment;

/// Prints `module` with `comments` re-attached; `source` is the text both
/// were produced from, used to read the gaps between them.
pub(crate) fn print_module(module: &Module, comments: &[Comment], source: &str) -> String {
    let mut printer = Printer::default();
    printer.comments = comments.to_vec();
    source.clone_into(&mut printer.source);
    let mut previous_end = 0;
    for declaration in &module.declarations {
        let span = declaration.span();
        let (start, end) = (span.start as usize, span.end as usize);

        for comment in printer.take_comments(start) {
            printer.blank_line_before(previous_end, comment.span.start as usize);
            printer.push_str(&comment.text);
            printer.push('\n');
            previous_end = comment.span.end as usize;
        }
        printer.blank_line_before(previous_end, start.max(previous_end));
        let mark = printer.len();
        printer.declaration(declaration, 0);
        printer.hoist_comments(mark, end, 0);
        printer.trailing_comment(end);
        printer.push('\n');
        previous_end = end;
    }
    for comment in printer.take_comments(usize::MAX) {
        printer.push_str(&comment.text);
        printer.push('\n');
    }
    printer.push(END_OF_MODULE);
    printer.push('\n');
    printer.finish()
}

impl Printer {
    /// The comments not yet emitted that start before `limit`. Comments are
    /// in source order, so everything before the cursor is done.
    fn take_comments(&mut self, limit: usize) -> Vec<Comment> {
        let first = self.next_comment;
        while self
            .comments
            .get(self.next_comment)
            .is_some_and(|c| (c.span.start as usize) < limit)
        {
            self.next_comment += 1;
        }
        self.comments[first..self.next_comment].to_vec()
    }

    /// Emits one blank line when the source had at least one between `from`
    /// and `to`, except at the very start of the output.
    fn blank_line_before(&mut self, from: usize, to: usize) {
        if !self.is_empty() && has_blank_line(&self.source, from, to) {
            self.push('\n');
        }
    }

    /// Prints an anchor on its own line at `level`: the comments before
    /// `start`, then `print`, keeping what else lies before `end` above it.
    pub(crate) fn anchored(
        &mut self,
        start: usize,
        end: usize,
        level: usize,
        print: impl FnOnce(&mut Self),
    ) {
        self.comment_lines(start, level);
        let mark = self.len();
        self.indent(level);
        print(self);
        self.hoist_comments(mark, end, level);
    }

    /// Emits the comments before `limit`, one per line at `level`.
    pub(crate) fn comment_lines(&mut self, limit: usize, level: usize) {
        for comment in self.take_comments(limit) {
            self.indent(level);
            self.push_str(&comment.text);
            self.push('\n');
        }
    }

    /// Emits the comments that precede the `close` ending the current block:
    /// the parser's spans stop short of it.
    pub(crate) fn closing_comments(&mut self, close: char, level: usize) {
        while let Some(comment) = self.comments.get(self.next_comment) {
            let (start, end) = (comment.span.start as usize, comment.span.end as usize);
            let mut rest = self.source.get(end..).unwrap_or_default().trim_start();
            while rest.starts_with("//") {
                rest = rest
                    .split_once('\n')
                    .map_or("", |(_, after)| after.trim_start());
            }
            if !rest.starts_with(close) {
                break;
            }
            self.comment_lines(start + 1, level);
        }
    }

    /// Puts the comments before `end` that nothing inside claimed at `mark`,
    /// the start of the line being closed.
    fn hoist_comments(&mut self, mark: usize, end: usize, level: usize) {
        let comments = self.take_comments(end);
        if comments.is_empty() {
            return;
        }
        let tail = self.split_off(mark);
        for comment in comments {
            self.indent(level);
            self.push_str(&comment.text);
            self.push('\n');
        }
        self.push_str(&tail);
    }

    /// Keeps a comment that sits on the line ending at `end` on that line.
    pub(crate) fn trailing_comment(&mut self, end: usize) {
        let Some(comment) = self.comments.get(self.next_comment) else {
            return;
        };
        let from = comment.span.start as usize;
        let on_same_line = from >= end
            && self
                .source
                .get(end..from)
                .is_some_and(|gap| !gap.contains('\n'));
        if on_same_line {
            let text = comment.text.clone();
            self.push(' ');
            self.push_str(&text);
            self.next_comment += 1;
        }
    }
}

/// Whether `source[from..to]` holds an empty line: two line breaks with only
/// whitespace between them.
fn has_blank_line(source: &str, from: usize, to: usize) -> bool {
    source.get(from..to).is_some_and(|gap| {
        let mut newlines = 0;
        for c in gap.chars() {
            match c {
                '\n' => newlines += 1,
                c if c.is_whitespace() => {}
                _ => newlines = 0,
            }
            if newlines >= 2 {
                return true;
            }
        }
        false
    })
}

#[cfg(test)]
mod tests {
    use super::has_blank_line;
    use crate::testing::format_source_with_comments as format;

    #[test]
    fn has_blank_line_needs_two_line_breaks_with_only_whitespace_between() {
        assert!(has_blank_line("a\n\nb", 1, 3));
        assert!(has_blank_line("a\n  \t\nb", 1, 6));
        assert!(!has_blank_line("a\nb", 1, 2));
        assert!(!has_blank_line("a\n b\n", 0, 5));
    }

    #[test]
    fn has_blank_line_on_an_invalid_range_is_false() {
        assert!(!has_blank_line("ab", 1, 99));
        assert!(!has_blank_line("é", 1, 2));
    }

    #[test]
    fn a_comment_between_declarations_stays_between_them() {
        assert_eq!(
            format("a ≔ 1\n// note\nb ≔ 2\n❧"),
            "a ≔ 1\n// note\nb ≔ 2\n❧\n"
        );
    }

    #[test]
    fn a_trailing_comment_stays_on_its_line() {
        assert_eq!(format("a ≔ 1 // one\nb ≔ 2\n❧"), "a ≔ 1 // one\nb ≔ 2\n❧\n");
    }

    #[test]
    fn a_comment_after_the_last_declaration_is_kept() {
        assert_eq!(format("a ≔ 1\n// end\n❧"), "a ≔ 1\n// end\n❧\n");
    }

    #[test]
    fn a_blank_line_is_kept_as_exactly_one() {
        assert_eq!(format("a ≔ 1\n\n\n\nb ≔ 2\n❧"), "a ≔ 1\n\nb ≔ 2\n❧\n");
    }

    #[test]
    fn no_blank_line_is_invented() {
        assert_eq!(format("a ≔ 1\nb ≔ 2\n❧"), "a ≔ 1\nb ≔ 2\n❧\n");
    }

    #[test]
    fn a_blank_line_before_a_leading_comment_is_kept() {
        assert_eq!(
            format("a ≔ 1\n\n// about b\nb ≔ 2\n❧"),
            "a ≔ 1\n\n// about b\nb ≔ 2\n❧\n"
        );
    }

    #[test]
    fn comments_stay_with_local_bindings_and_arms() {
        let source = "λf(a: ⟁): ⟁ → (\n  // first\n  x ≔ a // one\n  // result\n  ⟡ x {\n    \
                      // zero\n    0 → 1 ⟢ // why\n    _ → x\n    // done\n  }\n)\n❧\n";
        assert_eq!(format(source), source);
    }

    #[test]
    fn a_comment_before_the_closing_parenthesis_stays_inside() {
        let source = "λf(a: ⟁): ⟁ → (\n  x ≔ a\n  x\n  // one\n  // two\n)\n❧\n";
        assert_eq!(format(source), source);
    }

    #[test]
    fn a_comment_with_no_line_of_its_own_moves_above_the_anchor() {
        let out = format("a ≔ [1, // one\n  2]\n❧");
        assert_eq!(out, "// one\na ≔ [1, 2]\n❧\n");
    }

    #[test]
    fn no_leading_blank_line_at_the_start_of_the_file() {
        assert_eq!(format("\n\n// top\na ≔ 1\n❧"), "// top\na ≔ 1\n❧\n");
    }

    #[test]
    fn an_empty_module_is_just_the_terminator() {
        assert_eq!(format("❧"), "❧\n");
    }
}
