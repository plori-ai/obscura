use super::{parser, Base, Context, Expr, Function};
use cssparser::{Parser, ParserInput};

#[derive(serde::Serialize)]
pub enum NumericNode {
    Unit(f64, String),
    Sum(Vec<Self>),
    Product(Vec<Self>),
    Negate(Box<Self>),
    Invert(Box<Self>),
    Min(Vec<Self>),
    Max(Vec<Self>),
    Clamp(Vec<Self>),
}

impl NumericNode {
    fn from_expr(expr: Expr) -> Option<Self> {
        match expr {
            Expr::Literal(n, unit) => Some(Self::Unit(n, match unit.as_str() {
                "" => "number".into(), "%" => "percent".into(), _ => unit,
            })),
            Expr::Sum(terms) => Some(Self::Sum(terms.into_iter().map(|(negative, term)| {
                let node = Self::from_expr(term)?;
                Some(if negative { Self::Negate(Box::new(node)) } else { node })
            }).collect::<Option<_>>()?)),
            Expr::Product(terms) => Some(Self::Product(terms.into_iter().map(|(inverse, term)| {
                let node = Self::from_expr(term)?;
                Some(if inverse { Self::Invert(Box::new(node)) } else { node })
            }).collect::<Option<_>>()?)),
            Expr::Call(f, args) => {
                let nodes = args.into_iter().map(Self::from_expr).collect::<Option<_>>()?;
                match f {
                    Function::Min => Some(Self::Min(nodes)), Function::Max => Some(Self::Max(nodes)),
                    Function::Clamp => Some(Self::Clamp(nodes)), _ => None,
                }
            }
            _ => None,
        }
    }
}

pub fn typed_calculation(text: &str) -> Option<NumericNode> {
    let mut input = ParserInput::new(text);
    let mut p = Parser::new(&mut input);
    let start = p.state();
    let name = p.expect_function().ok()?.to_ascii_lowercase();
    if !matches!(name.as_str(), "calc" | "min" | "max" | "clamp") { return None; }
    p.reset(&start);
    let expr = parser::atom(&mut p, 0, parser::Mode::Calculation)?;
    p.expect_exhausted().ok()?;
    if expr.ty(None).is_none() && ![Base::Length, Base::Angle, Base::Time, Base::Frequency, Base::Flex, Base::Resolution]
        .iter().any(|&base| expr.ty(Some(base)).is_some()) { return None; }
    let node = NumericNode::from_expr(expr.simplify(Context::default()))?;
    Some(if name == "calc" && matches!(node, NumericNode::Unit(..)) { NumericNode::Sum(vec![node]) } else { node })
}
