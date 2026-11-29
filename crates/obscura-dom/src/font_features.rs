use cssparser::{AtRuleParser, CowRcStr, Delimiter, ParseError, Parser, ParserInput, ParserState,
    QualifiedRuleParser, StyleSheetParser};

struct FeatureBlocks<F>(F);

impl<'i, F> QualifiedRuleParser<'i> for FeatureBlocks<F> {
    type Prelude = ();
    type QualifiedRule = ();
    type Error = ();
}

impl<'i, F: FnMut(&str, &str, Vec<u32>)> AtRuleParser<'i> for FeatureBlocks<F> {
    type Prelude = (String, usize);
    type AtRule = ();
    type Error = ();

    fn parse_prelude<'t>(&mut self, name: CowRcStr<'i>, input: &mut Parser<'i, 't>)
        -> Result<Self::Prelude, ParseError<'i, ()>>
    {
        input.expect_exhausted()?;
        let kind = name.to_ascii_lowercase();
        let limit = match kind.as_str() {
            "styleset" => usize::MAX,
            "character-variant" => 2,
            "annotation" | "ornaments" | "stylistic" | "swash" => 1,
            _ => return Err(input.new_custom_error(())),
        };
        Ok((kind, limit))
    }

    fn parse_block<'t>(&mut self, (kind, limit): Self::Prelude, _: &ParserState,
        block: &mut Parser<'i, 't>) -> Result<(), ParseError<'i, ()>>
    {
        let mut entries = Vec::new();
        while !block.is_exhausted() {
            let entry = block.parse_until_before::<_, _, ()>(Delimiter::Semicolon, |p| {
                let key = p.expect_ident_cloned()?;
                p.expect_colon()?;
                let mut values = Vec::new();
                while !p.is_exhausted() {
                    let n = p.expect_integer()?;
                    if n < 0 || values.len() == limit { return Err(p.new_custom_error(())); }
                    values.push(n as u32);
                }
                if values.is_empty() { return Err(p.new_custom_error(())); }
                Ok((key, values))
            })?;
            entries.push(entry);
            if block.expect_semicolon().is_err() { break; }
        }
        for (key, values) in entries { (self.0)(&kind, &key, values); }
        Ok(())
    }
}

pub fn visit_values(body: &str, visit: impl FnMut(&str, &str, Vec<u32>)) {
    let mut input = ParserInput::new(body);
    let mut parser = Parser::new(&mut input);
    for _ in StyleSheetParser::new(&mut parser, &mut FeatureBlocks(visit)) {}
}

pub fn serialize_name(name: &str) -> String {
    let mut css = String::new();
    cssparser::serialize_identifier(name, &mut css).expect("writing to a String cannot fail");
    css
}
