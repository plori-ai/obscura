use super::{ContainerQueryComparison as Op, StyleQueryValues};
use cssparser::{Parser, ParserInput, Token};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Range {
    operands: Vec<String>,
    comparisons: Vec<Op>,
}

impl Range {
    pub(super) fn parse(source: &str) -> Option<Self> {
        let mut input = ParserInput::new(source);
        let mut parser = Parser::new(&mut input);
        let mut operands = Vec::new();
        let mut comparisons = Vec::new();
        loop {
            parser.skip_whitespace();
            let pos = parser.position();
            match parser.next().ok()? {
                Token::Number { .. } | Token::Dimension { .. } | Token::Percentage { .. } | Token::Ident(_) => (),
                Token::Function(_) => parser.parse_nested_block(|p| {
                    while p.next_including_whitespace_and_comments().is_ok() {}
                    Ok::<_, cssparser::ParseError<'_, ()>>(())
                }).ok()?,
                _ => return None,
            }
            operands.push(parser.slice_from(pos).to_owned());
            if parser.is_exhausted() { break; }
            let op = match parser.next().ok()? {
                Token::Delim('<') => Op::LessThan, Token::Delim('>') => Op::GreaterThan,
                Token::Delim('=') => Op::Equal, _ => return None,
            };
            let equal = parser.try_parse(|p| match p.next_including_whitespace() {
                Ok(Token::Delim('=')) => Ok(()), _ => Err(()),
            }).is_ok();
            comparisons.push(match (op, equal) {
                (Op::LessThan, true) => Op::Max, (Op::GreaterThan, true) => Op::Min,
                (_, true) => return None, (op, _) => op,
            });
            if comparisons.len() > 2 { return None; }
        }
        if comparisons.is_empty() { return None; }
        if let [a, b] = comparisons.as_slice() {
            let increasing = |op: &Op| matches!(op, Op::Max | Op::LessThan);
            if *a == Op::Equal || *b == Op::Equal || increasing(a) != increasing(b) { return None; }
        }
        Some(Self { operands, comparisons })
    }

    pub(super) fn evaluate(&self, values: &StyleQueryValues, root: f32) -> bool {
        let resolve = |operand: &str| {
            let text = if operand.starts_with("--") { values.props.get(operand)?.clone() }
                else { super::substitute_var_value(operand, values.props, 0)? };
            crate::style::math::query_numeric(&text, values.font, root, values.viewport, values.line)
        };
        let mut operands = self.operands.iter().map(|s| resolve(s));
        let Some(Some(mut a)) = operands.next() else { return false };
        for (op, b) in self.comparisons.iter().zip(operands) {
            let Some(b) = b else { return false };
            if a.0 != b.0 { return false; }
            let matches = match op {
                Op::Equal => a.1 == b.1, Op::Max => a.1 <= b.1, Op::Min => a.1 >= b.1,
                Op::LessThan => a.1 < b.1, Op::GreaterThan => a.1 > b.1,
            };
            if !matches { return false; }
            a = b;
        }
        true
    }
}
