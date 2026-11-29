mod standard;

use cssparser::{Parser, ParserInput};
use std::collections::HashMap;

fn identifier(name: &str) -> String {
    let mut css = String::new();
    cssparser::serialize_identifier(name, &mut css).unwrap();
    css
}

fn string(value: &str) -> String {
    let mut css = String::new();
    cssparser::serialize_string(value, &mut css).unwrap();
    css
}

fn custom_ident(p: &mut Parser<'_, '_>) -> Option<String> {
    let value = p.expect_ident_cloned().ok()?;
    if matches!(value.to_ascii_lowercase().as_str(), "inherit" | "initial" | "unset" | "default" | "revert" | "revert-layer" | "revert-rule") { return None; }
    Some(value.to_string())
}

fn reference(p: &mut Parser<'_, '_>) -> Option<String> {
    let name = custom_ident(p)?;
    if name.eq_ignore_ascii_case("none") { return None; }
    let lower = name.to_ascii_lowercase();
    let predefined = matches!(lower.as_str(), "disclosure-open" | "disclosure-closed" | "japanese-informal" |
        "japanese-formal" | "korean-hangul-formal" | "korean-hanja-informal" | "korean-hanja-formal" |
        "simp-chinese-informal" | "simp-chinese-formal" | "trad-chinese-informal" | "trad-chinese-formal" |
        "hebrew" | "georgian" | "ethiopic-numeric" | "hiragana-iroha" | "katakana-iroha")
        || standard::contains(&lower) || builtin(&lower, 1).is_some();
    Some(if predefined { lower } else { name })
}

pub fn name(input: &str) -> Option<String> {
    let mut input = ParserInput::new(input);
    let mut parser = Parser::new(&mut input);
    let name = reference(&mut parser)?;
    parser.expect_exhausted().ok()?;
    (!matches!(name.to_ascii_lowercase().as_str(), "decimal" | "disc" | "circle" | "square" | "disclosure-open" | "disclosure-closed")).then_some(name)
}

#[derive(Clone, Debug)]
enum Symbol { Text(String, bool), Url(String) }

impl Symbol {
    fn parse(p: &mut Parser<'_, '_>) -> Option<Self> {
        if let Ok(text) = p.try_parse(|p| p.expect_string_cloned()) { return Some(Self::Text(text.to_string(), true)); }
        if let Ok(url) = p.try_parse(|p| p.expect_url()) { return Some(Self::Url(url.to_string())); }
        custom_ident(p).map(|v| Self::Text(v, false))
    }
    fn css(&self) -> String {
        match self {
            Self::Text(text, true) => string(text),
            Self::Text(text, false) => identifier(text),
            Self::Url(url) => format!("url({})", string(url)),
        }
    }
    fn text(&self) -> Option<&str> {
        match self { Self::Text(text, _) => Some(text), Self::Url(_) => None }
    }
}

#[derive(Clone, Debug)]
enum Value {
    System(String, Option<i32>), Extends(String), Name(String), Symbols(Vec<Symbol>),
    Weights(Vec<(u32, Symbol)>), Ranges(Vec<(i32,i32)>), Auto,
}

fn integer(p: &mut Parser<'_, '_>) -> Option<i32> {
    if let Ok(value) = p.try_parse(|p| p.expect_integer()) { return Some(value); }
    let start = p.position();
    p.expect_function().ok()?;
    p.parse_nested_block(|q| {
        while q.next().is_ok() {}
        Ok::<_, cssparser::ParseError<'_, ()>>(())
    }).ok()?;
    let (unit, number) = crate::style::math::query_numeric(p.slice_from(start), 16., 16., (0., 0.), (19.2, 19.2))?;
    (unit.is_empty() && number.is_finite()).then(|| (number + 0.5).floor() as i32)
}

fn weight(p: &mut Parser<'_, '_>) -> Option<(u32, Symbol)> {
    if let Ok(n) = p.try_parse(|p| integer(p).ok_or(())) { return Some((n.try_into().ok()?, Symbol::parse(p)?)); }
    let symbol = Symbol::parse(p)?;
    Some((integer(p)?.try_into().ok()?, symbol))
}

impl Value {
    fn parse(key: &str, text: &str) -> Option<Self> {
        let mut input = ParserInput::new(text);
        let p = &mut Parser::new(&mut input);
        let result = match key {
            "system" => {
                let kind = p.expect_ident_cloned().ok()?.to_ascii_lowercase();
                match kind.as_str() {
                    "extends" => Self::Extends(reference(p)?),
                    "fixed" => Self::System(kind,p.try_parse(|p| integer(p).ok_or(())).ok()),
                    "cyclic" | "symbolic" | "alphabetic" | "numeric" | "additive" => Self::System(kind,None),
                    _ => return None,
                }
            }
            "fallback" | "speak-as" => Self::Name(reference(p)?),
            "range" if p.try_parse(|p| p.expect_ident_matching("auto")).is_ok() => Self::Auto,
            "range" => {
                let mut ranges = Vec::new();
                loop {
                    let mut bound = |infinite| if p.try_parse(|p| p.expect_ident_matching("infinite")).is_ok() { Some(infinite) } else { integer(p) };
                    let pair = (bound(i32::MIN)?, bound(i32::MAX)?);
                    if pair.0 > pair.1 { return None; }
                    ranges.push(pair);
                    if p.is_exhausted() { break; }
                    p.expect_comma().ok()?;
                }
                Self::Ranges(ranges)
            }
            "additive-symbols" | "pad" => {
                let mut pairs = vec![weight(p)?];
                while key == "additive-symbols" && !p.is_exhausted() {
                    p.expect_comma().ok()?;
                    let next = weight(p)?;
                    if pairs.last()?.0 <= next.0 { return None; }
                    pairs.push(next);
                }
                Self::Weights(pairs)
            }
            "symbols" | "prefix" | "suffix" | "negative" => {
                let mut list = vec![Symbol::parse(p)?];
                while !p.is_exhausted() {
                    if key != "symbols" && (key != "negative" || list.len() >= 2) { return None; }
                    list.push(Symbol::parse(p)?);
                }
                Self::Symbols(list)
            }
            _ => return None,
        };
        p.expect_exhausted().ok()?;
        Some(result)
    }

    fn css(&self) -> String {
        match self {
            Self::System(s,None) => s.clone(), Self::System(s,Some(n)) => format!("{s} {n}"),
            Self::Extends(s) => format!("extends {}",identifier(s)), Self::Name(s) => identifier(s),
            Self::Symbols(values) => values.iter().map(Symbol::css).collect::<Vec<_>>().join(" "),
            Self::Weights(pairs) => pairs.iter().map(|(n,s)| format!("{n} {}",s.css())).collect::<Vec<_>>().join(", "),
            Self::Ranges(ranges) => ranges.iter().map(|(a,b)| {
                let bound = |v: i32, infinite| if v == infinite { "infinite".to_owned() } else {v.to_string()};
                format!("{} {}",bound(*a,i32::MIN),bound(*b,i32::MAX))
            }).collect::<Vec<_>>().join(", "),
            Self::Auto => "auto".into(),
        }
    }
}

#[derive(Default)]
pub(crate) struct Rule(Vec<(String, Value)>);

impl Rule {
    pub fn parse(body: &str) -> Self {
        let mut rule = Self::default();
        for decl in crate::style::split_declarations(body) {
            let Some((key,text)) = decl.split_once(':') else { continue };
            let key = key.trim().to_ascii_lowercase();
            if let Some(value) = Value::parse(&key,text) {
                if let Some((_,prev)) = rule.0.iter_mut().find(|(k,_)| k == &key) { *prev = value; }
                else { rule.0.push((key,value)); }
            }
        }
        rule
    }
    pub(crate) fn defines_style(&self) -> bool {
        let symbols = match self.get("symbols") { Some(Value::Symbols(list)) => list.len(), _ => 0 };
        match self.get("system") {
            Some(Value::Extends(_)) => symbols == 0 && self.get("additive-symbols").is_none(),
            Some(Value::System(kind, _)) if kind == "additive" => self.get("additive-symbols").is_some(),
            Some(Value::System(kind, _)) if matches!(kind.as_str(), "numeric" | "alphabetic") => symbols >= 2,
            _ => symbols >= 1,
        }
    }

    fn get(&self, key: &str) -> Option<&Value> { self.0.iter().find(|(k,_)| k == key).map(|(_,v)| v) }
}

pub fn cssom(prelude: &str, body: &str) -> Option<(String,String,Vec<(String,String)>)> {
    let name = name(prelude)?;
    let fields = Rule::parse(body).0.into_iter().map(|(k,v)| (k,v.css())).collect();
    Some((identifier(&name), name, fields))
}

pub fn descriptor(key: &str, text: &str) -> Option<String> { Some(Value::parse(key,text)?.css()) }

fn lookup<'a>(rules: &'a HashMap<String, Rule>, name: &str) -> Option<&'a Rule> {
    rules.get(name).or_else(|| standard::get(name))
}

fn inheritance<'a>(rule: &'a Rule, rules: &'a HashMap<String, Rule>) -> (Vec<&'a Rule>, &'a str) {
    let mut chain = vec![rule];
    loop {
        match chain.last().and_then(|r| r.get("system")) {
            Some(Value::Extends(parent)) => {
                let Some(base) = lookup(rules, parent) else {
                    let system = if builtin(parent, 1).is_some() { parent } else { "decimal" };
                    return (chain, system);
                };
                if let Some(index) = chain.iter().position(|r| std::ptr::eq(*r, base)) {
                    chain.truncate(index + 1);
                    return (chain, "decimal");
                }
                chain.push(base);
            }
            Some(Value::System(name, _)) => return (chain, name),
            _ => return (chain, "symbolic"),
        }
    }
}

pub(crate) fn format(rules: &HashMap<String,Rule>, name: &str, value: i32) -> String {
    let mut visited = Vec::new();
    let mut current = name;
    let anonymous_rule = name.starts_with("symbols(").then(|| anonymous(name)).flatten();
    let mut initial = anonymous_rule.as_ref();
    while let Some(rule) = initial.take().or_else(|| lookup(rules, current)) {
        if visited.contains(&current) { return value.to_string(); }
        visited.push(current);
        let (chain, system) = inheritance(rule, rules);
        let get = |key| chain.iter().find_map(|r| r.get(key));
        let first = match chain.last().and_then(|r| r.get("system")) {
            Some(Value::System(_, Some(n))) => *n,
            _ => 1,
        };
        let in_range = match get("range") {
            Some(Value::Ranges(rs)) => rs.iter().any(|(a,b)| (*a..=*b).contains(&value)),
            _ => match system {
                "alphabetic" | "symbolic" | "lower-alpha" | "upper-alpha" | "lower-latin" | "upper-latin" |
                "lower-greek" | "hiragana" | "katakana" => value > 0,
                "upper-roman" | "lower-roman" => (1..=3999).contains(&value),
                "additive" | "cjk-decimal" => value >= 0,
                _ => true,
            },
        };
        if in_range {
            let render = || -> Option<String> {
                let negative = value < 0 && !matches!(system,"fixed"|"cyclic");
                let mut n = value.unsigned_abs();
                let mut parts = Vec::new();
                let mut bytes = 0usize;
                let mut add = |symbol: &Symbol, count: u32| {
                    let text = symbol.text()?;
                    bytes = bytes.checked_add(text.len().checked_mul(count as usize)?)?;
                    if bytes > 131072 || count as usize > 131072usize.saturating_sub(parts.len()) { return None; }
                    parts.extend(std::iter::repeat_n(text.to_owned(),count as usize));
                    Some(())
                };
                if system == "additive" {
                    let Some(Value::Weights(weights)) = get("additive-symbols") else { return None };
                    for (weight,symbol) in weights {
                        if *weight == 0 { if value == 0 { add(symbol,1)?; } }
                        else { add(symbol,n / weight)?; n %= weight; }
                    }
                    if n != 0 || parts.is_empty() { return None; }
                } else if let Some(symbols) = chinese_symbols(system) {
                    parts.push(chinese_magnitude(&symbols, n)?);
                } else if let Some(text) = i32::try_from(n).ok().and_then(|n| builtin(system, n)) { parts.push(text); }
                else {
                    let Some(Value::Symbols(symbols)) = get("symbols") else { return None };
                    let len = symbols.len() as u32;
                    match system {
                        "cyclic" => add(&symbols[(i64::from(value)-1).rem_euclid(i64::from(len)) as usize],1)?,
                        "fixed" => add(symbols.get(usize::try_from(i64::from(value)-i64::from(first)).ok()?)?,1)?,
                        "symbolic" if n > 0 => add(&symbols[((n-1)%len) as usize],(n-1)/len+1)?,
                        "numeric" | "alphabetic" if len >= 2 => {
                            loop {
                                if system == "alphabetic" { n = n.checked_sub(1)?; }
                                add(&symbols[(n%len) as usize],1)?;
                                n /= len;
                                if n == 0 { break; }
                            }
                            parts.reverse();
                        }
                        _ => return None,
                    }
                }
                let (prefix,suffix) = if negative {
                    match get("negative") {
                        Some(Value::Symbols(s)) => (s.first()?.text()?,s.get(1).and_then(Symbol::text).unwrap_or("")),
                        _ => (chinese_symbols(system).map_or("-", |symbols| symbols.negative),""),
                    }
                } else { ("","") };
                let mut out = String::from(prefix);
                if let Some(Value::Weights(pair)) = get("pad") {
                    use unicode_segmentation::UnicodeSegmentation;
                    let symbols = parts.concat().graphemes(true).count()
                        + prefix.graphemes(true).count() + suffix.graphemes(true).count();
                    let count = (pair[0].0 as usize).saturating_sub(symbols);
                    let pad = pair[0].1.text()?;
                    if count.saturating_mul(pad.len()) > 131072 { return None; }
                    out.push_str(&pad.repeat(count));
                }
                for part in parts { out.push_str(&part); }
                out.push_str(suffix);
                Some(out)
            };
            if let Some(result) = render() { return result; }
        }
        current = match get("fallback") { Some(Value::Name(n)) => n, _ if chinese_symbols(system).is_some() => "cjk-decimal", _ => "decimal" };
    }
    builtin(current,value).unwrap_or_else(|| value.to_string())
}

fn anonymous(text: &str) -> Option<Rule> {
    let mut input = ParserInput::new(text);
    let mut parser = Parser::new(&mut input);
    parser.expect_function_matching("symbols").ok()?;
    let rule = parser.parse_nested_block(|p| {
        let system = p.try_parse(|p| p.expect_ident_cloned()).ok()
            .map_or_else(|| "symbolic".to_owned(), |v| v.to_ascii_lowercase());
        if !matches!(system.as_str(), "cyclic" | "fixed" | "symbolic" | "numeric" | "alphabetic") {
            return Err(p.new_custom_error::<(), ()>(()));
        }
        let mut symbols = Vec::new();
        while !p.is_exhausted() {
            symbols.push(Symbol::Text(p.expect_string_cloned()?.to_string(), true));
        }
        let rule = Rule(vec![("system".into(), Value::System(system, None)), ("symbols".into(), Value::Symbols(symbols))]);
        if !rule.defines_style() { return Err(p.new_custom_error(())); }
        Ok(rule)
    }).ok()?;
    parser.expect_exhausted().ok()?;
    Some(rule)
}

pub(crate) fn type_name(text: &str) -> Option<String> {
    if text.contains('(') {
        if let Some(rule) = anonymous(text) {
            let system = rule.get("system")?.css();
            let symbols = rule.get("symbols")?.css();
            return Some(if system == "symbolic" { format!("symbols({symbols})") } else { format!("symbols({system} {symbols})") });
        }
    }
    let mut input = ParserInput::new(text);
    let p = &mut Parser::new(&mut input);
    let name = if let Ok(value) = p.try_parse(|p| p.expect_string_cloned()) {
        string(&value)
    } else { identifier(&reference(p)?) };
    p.expect_exhausted().ok()?;
    Some(name)
}

struct ChineseSymbols {
    digits: &'static str,
    places: &'static str,
    groups: [char; 2],
    negative: &'static str,
    informal: bool,
}

fn chinese_symbols(name: &str) -> Option<ChineseSymbols> {
    let (traditional, informal) = match name {
        "simp-chinese-informal" => (false, true),
        "simp-chinese-formal" => (false, false),
        "trad-chinese-informal" | "cjk-ideographic" => (true, true),
        "trad-chinese-formal" => (true, false),
        _ => return None,
    };
    Some(ChineseSymbols {
        digits: if informal { "零一二三四五六七八九" } else if traditional { "零壹貳參肆伍陸柒捌玖" } else { "零壹贰叁肆伍陆柒捌玖" },
        places: if informal { "十百千" } else { "拾佰仟" },
        groups: if traditional { ['萬', '億'] } else { ['万', '亿'] },
        negative: if traditional { "負" } else { "负" },
        informal,
    })
}

fn chinese_magnitude(symbols: &ChineseSymbols, number: u32) -> Option<String> {
    if number == 0 { return Some("零".into()); }
    let mut out = String::new();
    let mut written = false;
    let mut zero = false;
    // CSS Counter Styles §7.1 groups Chinese numerals in powers of ten thousand.
    for group_index in (0..=2u32).rev() {
        let group = number / 10_000u32.pow(group_index) % 10_000;
        if group == 0 {
            zero |= written;
            continue;
        }
        for place in (0..4).rev() {
            let digit = group / 10u32.pow(place) % 10;
            if digit == 0 {
                zero |= written;
                continue;
            }
            if zero { out.push('零'); }
            zero = false;
            if !(symbols.informal && place == 1 && (10..20).contains(&group)) {
                out.push(symbols.digits.chars().nth(digit as usize)?);
            }
            if place > 0 { out.push(symbols.places.chars().nth(place as usize - 1)?); }
            written = true;
        }
        zero = false;
        if group_index > 0 { out.push(symbols.groups[group_index as usize - 1]); }
    }
    Some(out)
}

fn builtin(name: &str, value: i32) -> Option<String> {
    // CSS Counter Styles 3 section 6.4: the disclosure styles' symbols; the list item picks the right-to-left closed form.
    match name { "disc" => return Some("•".into()), "circle" => return Some("◦".into()), "square" => return Some("▪".into()),
        "disclosure-open" => return Some("▾".into()), "disclosure-closed" => return Some("▸".into()), _ => () }

    if let Some(symbols) = chinese_symbols(name) {
        let mut text = chinese_magnitude(&symbols, value.unsigned_abs())?;
        if value < 0 { text.insert_str(0, symbols.negative); }
        return Some(text);
    }
    let zero = match name {
        "arabic-indic" => '٠', "persian" | "urdu" => '۰', "bengali" => '০', "cambodian" | "khmer" => '០',
        "devanagari" => '०', "gujarati" => '૦', "gurmukhi" => '੦', "kannada" => '೦', "lao" => '໐',
        "malayalam" => '൦', "mongolian" => '᠐', "myanmar" => '၀', "oriya" => '୦', "tamil" => '௦',
        "telugu" => '౦', "thai" => '๐', "tibetan" => '༠', "full-width" => '０', _ => '\0',
    };
    if zero != '\0' {
        return Some(value.to_string().chars().map(|c| c.to_digit(10)
            .and_then(|n| char::from_u32(zero as u32 + n)).unwrap_or(c)).collect());
    }
    if name == "cjk-decimal" {
        if value < 0 { return Some(value.to_string()); }
        return Some(value.to_string().chars().filter_map(|c| "〇一二三四五六七八九".chars().nth(c.to_digit(10)? as usize)).collect());
    }
    let alphabet = match name {
        "lower-greek" => "αβγδεζηθικλμνξοπρστυφχψω",
        "hiragana" => "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわゐゑをん",
        "katakana" => "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヰヱヲン",
        _ => "",
    };
    if !alphabet.is_empty() && value > 0 {
        let len = alphabet.chars().count() as u32;
        let mut n = value as u32;
        let mut symbols = Vec::new();
        while n != 0 { n -= 1; symbols.push(alphabet.chars().nth((n%len) as usize)?); n /= len; }
        return Some(symbols.into_iter().rev().collect());
    }
    if matches!(name,"armenian"|"lower-armenian"|"upper-armenian") && (1..=9999).contains(&value) {
        let base = if name == "lower-armenian" { 'ա' } else { 'Ա' } as u32;
        let mut out = String::new();
        for i in (0..4).rev() {
            let digit = value as u32 / 10u32.pow(i) % 10;
            if digit != 0 { out.push(char::from_u32(base+9*i+digit-1)?); }
        }
        return Some(out);
    }
    crate::css::predefined_counter(name).map(|style| crate::css::format_counter_value(value,style))
}

pub(crate) fn marker(rules: &HashMap<String,Rule>, name: &str, n: i32) -> String {
    let mut input = ParserInput::new(name);
    if let Ok(literal) = Parser::new(&mut input).expect_string_cloned() { return literal.to_string(); }
    let chain = lookup(rules, name).map(|rule| inheritance(rule, rules));
    let symbol = |key| chain.as_ref().and_then(|(rules, _)| rules.iter().find_map(|rule| match rule.get(key) {
        Some(Value::Symbols(s)) => s.first()?.text(), _ => None,
    }));
    let current = chain.as_ref().map_or(name, |(_, system)| *system);
    let prefix = symbol("prefix");
    let suffix = symbol("suffix");
    let default_suffix = match current {
        "disc" | "circle" | "square" | "disclosure-open" | "disclosure-closed" => " ",
        style if style.starts_with("symbols(") => " ",
        style if chinese_symbols(style).is_some() => "、",
        "cjk-decimal" | "cjk-earthly-branch" | "cjk-heavenly-stem" | "hiragana" | "katakana" => "、",
        _ => ". ",
    };
    format!("{}{}{}",prefix.unwrap_or(""),format(rules,name,n),suffix.unwrap_or(default_suffix))
}
