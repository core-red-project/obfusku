//! `↻` and `∀` (`ADR-039`).

use super::{PResult, Parser, starts_uppercase};
use crate::ast::{Expression, Loop, LoopKind, Statement};
use crate::lexer::TokenKind;

impl Parser<'_> {
    /// `LocalLoop ::= Loop Expression`.
    pub(super) fn parse_local_loop(&mut self) -> PResult<Expression> {
        let looping = self.parse_loop()?;
        if matches!(
            self.peek(),
            TokenKind::RParen | TokenKind::RBrace | TokenKind::Seal | TokenKind::Eof
        ) {
            return Err(self.error(
                "a loop is followed by what comes after it; write '∅' to return nothing \
                 (ADR-039)",
            ));
        }
        let rest = self.parse_expression()?;
        let span = looping.span.merge(rest.span());
        Ok(Expression::Loop {
            looping: Box::new(looping),
            rest: Some(Box::new(rest)),
            span,
        })
    }

    /// A `↻` or `∀` loop.
    fn parse_loop(&mut self) -> PResult<Loop> {
        let start = self.peek_span();
        if self.eat(&TokenKind::ForEach) {
            let (name, _) = self.ident("a name after '∀'")?;
            self.expect(&TokenKind::From, "'←'")?;
            let array = Box::new(self.parse_expression()?);
            let (body, end) = self.parse_body()?;
            return Ok(Loop {
                kind: LoopKind::For { name, array },
                body,
                span: start.merge(end),
            });
        }
        self.advance(); // consume '↻'
        // No expression starts with `{`, so a brace here opens a `do` body.
        if matches!(self.peek(), TokenKind::LBrace) {
            let (body, _) = self.parse_body()?;
            let condition = self.parse_expression()?;
            let span = start.merge(condition.span());
            Ok(Loop {
                kind: LoopKind::DoWhile(Box::new(condition)),
                body,
                span,
            })
        } else {
            let condition = self.parse_expression()?;
            let (body, end) = self.parse_body()?;
            Ok(Loop {
                kind: LoopKind::While(Box::new(condition)),
                body,
                span: start.merge(end),
            })
        }
    }

    /// The statements between braces.
    fn parse_body(&mut self) -> PResult<(Vec<Statement>, obfusku_diagnostics::Span)> {
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut body = vec![self.nested(Self::parse_statement)?];
        while !matches!(self.peek(), TokenKind::RBrace | TokenKind::Eof) {
            self.link()?;
            body.push(self.nested(Self::parse_statement)?);
        }
        let end = self.expect(&TokenKind::RBrace, "'}'")?;
        Ok((body, end))
    }

    /// One statement of a loop body.
    fn parse_statement(&mut self) -> PResult<Statement> {
        if matches!(self.peek(), TokenKind::Loop | TokenKind::ForEach) {
            let looping = self.parse_loop()?;
            let span = looping.span;
            return Ok(Statement::Run(Expression::Loop {
                looping: Box::new(looping),
                rest: None,
                span,
            }));
        }
        if let TokenKind::Ident(name) = self.peek()
            && !starts_uppercase(name)
            && matches!(self.peek_at(1), TokenKind::Bind)
        {
            return Ok(Statement::Bind(Box::new(self.parse_local_declaration()?)));
        }
        Ok(Statement::Run(self.parse_expression()?))
    }
}
