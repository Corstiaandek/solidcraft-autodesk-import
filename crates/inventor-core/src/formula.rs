//! The formula of a parameter as a tree, and the text parameters (FORMAT.md "Parameters",
//! "Formulas"). Read from the bytes of the nodes: `nodes` decodes none of these types but the
//! number and the reference to a parameter.

use crate::layouts;
use crate::nodes::{self as n, Model};

/// How deep a formula may nest before it counts as not read.
const DEEPEST: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub enum Formula {
    /// A number in cm, radians or without a unit, and its unit node.
    Number { value: f64, unit: u32 },
    /// The parameter node it names.
    Parameter(u32),
    /// `+`, `-`, `*` or `/` of two formulas.
    Binary(char, Box<Formula>, Box<Formula>),
    Negative(Box<Formula>),
    /// A formula in brackets.
    Group(Box<Formula>),
}

fn reference(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) & 0x7FFF_FFFF)
}

/// The formula in node `number`, or `None` when a node of it is of a kind or a length that
/// is not read (a function, a power, the longer nodes of old releases).
pub fn read(m: &Model, number: u32) -> Option<Formula> {
    read_at(m, number, 0)
}

fn read_at(m: &Model, number: u32, depth: usize) -> Option<Formula> {
    if depth > DEEPEST {
        return None;
    }
    let b = m.bytes(number)?;
    // after the head: the reference to the unit, then the operands
    let first = layouts::FORMULA_HEAD + 4;
    let operand = |k: usize| read_at(m, reference(b, first + 4 * k)?, depth + 1).map(Box::new);
    let binary = |op: char| {
        (b.len() == layouts::FORMULA_BINARY_LEN)
            .then(|| Some(Formula::Binary(op, operand(0)?, operand(1)?)))
            .flatten()
    };
    match m.type_of(number)? {
        n::FORMULA_NUMBER if b.len() == layouts::FORMULA_NUMBER_LEN => Some(Formula::Number {
            value: f64::from_le_bytes(b.get(first..first + 8)?.try_into().ok()?),
            unit: reference(b, layouts::FORMULA_HEAD)?,
        }),
        n::FORMULA_PARAMETER if b.len() == layouts::FORMULA_PARAMETER_LEN => {
            Some(Formula::Parameter(reference(b, first)?))
        }
        n::FORMULA_ADD => binary('+'),
        n::FORMULA_SUBTRACT => binary('-'),
        n::FORMULA_MULTIPLY => binary('*'),
        n::FORMULA_DIVIDE => binary('/'),
        n::FORMULA_NEGATE if b.len() == layouts::FORMULA_UNARY_LEN => {
            Some(Formula::Negative(operand(0)?))
        }
        n::FORMULA_GROUP if b.len() == layouts::FORMULA_UNARY_LEN => {
            Some(Formula::Group(operand(0)?))
        }
        _ => None,
    }
}

impl Formula {
    /// The parameter nodes the formula names, each once, in the order they stand.
    pub fn parameters(&self) -> Vec<u32> {
        fn walk(f: &Formula, out: &mut Vec<u32>) {
            match f {
                Formula::Number { .. } => {}
                Formula::Parameter(p) => {
                    if !out.contains(p) {
                        out.push(*p)
                    }
                }
                Formula::Binary(_, a, b) => {
                    walk(a, out);
                    walk(b, out)
                }
                Formula::Negative(a) | Formula::Group(a) => walk(a, out),
            }
        }
        let mut out = Vec::new();
        walk(self, &mut out);
        out
    }
}

/// What a formula comes to in SolidCraft's units: its value in mm, degrees or as a plain
/// number, the powers of length and of angle it has, and its text.
#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    pub value: f64,
    pub length: i32,
    pub angle: i32,
    pub text: String,
    /// 0 a sum or difference, 1 a product or quotient, 2 a sign, 3 anything that needs no
    /// brackets
    rank: u8,
}

impl Written {
    /// A number or a name: `value` in mm (`length` 1), degrees (`angle` 1) or plain.
    pub fn leaf(value: f64, length: i32, angle: i32, text: String) -> Written {
        Written {
            value,
            length,
            angle,
            rank: if text.starts_with('-') { 2 } else { 3 },
            text,
        }
    }

    fn bracketed(&self, at_least: u8) -> String {
        if self.rank >= at_least {
            self.text.clone()
        } else {
            format!("({})", self.text)
        }
    }
}

/// A number as text that reads back as the same number.
pub fn exact(v: f64) -> String {
    let v = if v == 0.0 { 0.0 } else { v };
    format!("{v}")
}

/// The formula in SolidCraft's words. `leaf` gives a number (value in cm or radians, unit
/// node) or a parameter (node) as SolidCraft has it, or `None` when it cannot be said.
/// `None` too when a sum adds unlike things, or a division is by nothing.
pub fn write(
    f: &Formula,
    leaf: &mut dyn FnMut(&Formula) -> Option<Written>,
) -> Option<Written> {
    Some(match f {
        Formula::Number { .. } | Formula::Parameter(_) => leaf(f)?,
        Formula::Group(a) => {
            let a = write(a, leaf)?;
            Written {
                text: format!("({})", a.text),
                rank: 3,
                ..a
            }
        }
        Formula::Negative(a) => {
            let a = write(a, leaf)?;
            Written {
                value: -a.value,
                text: format!("-{}", a.bracketed(3)),
                rank: 2,
                ..a
            }
        }
        Formula::Binary(op, a, b) => {
            let (a, b) = (write(a, leaf)?, write(b, leaf)?);
            let same = a.length == b.length && a.angle == b.angle;
            let (value, length, angle, rank) = match op {
                '+' if same => (a.value + b.value, a.length, a.angle, 0),
                '-' if same => (a.value - b.value, a.length, a.angle, 0),
                '*' => (a.value * b.value, a.length + b.length, a.angle + b.angle, 1),
                '/' if b.value != 0.0 => {
                    (a.value / b.value, a.length - b.length, a.angle - b.angle, 1)
                }
                _ => return None,
            };
            if !value.is_finite() {
                return None;
            }
            // the left side as it is unless it is a sum in a product; the right side in
            // brackets unless it is a number, a name or a product in a sum: the order of the
            // file's own operations stays
            let right = if b.rank == 3 || (b.rank == 1 && rank == 0) {
                b.text.clone()
            } else {
                format!("({})", b.text)
            };
            Written {
                value,
                length,
                angle,
                text: format!("{} {op} {right}", a.bracketed(rank)),
                rank,
            }
        }
    })
}

/// A text parameter `8367b125`: its name and its text.
pub fn text_parameter(m: &Model, number: u32) -> Option<(String, String)> {
    let b = m.bytes(number)?;
    let text16 = |at: usize| {
        let count = reference(b, at)? as usize;
        if b.get(at..at + 4)? != (count as u32).to_le_bytes() {
            return None;
        }
        let end = (at + 4).checked_add(count.checked_mul(2)?)?;
        let units: Vec<u16> = b
            .get(at + 4..end)?
            .chunks(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Some((String::from_utf16(&units).ok()?, end))
    };
    let (name, at) = text16(m.layout.head_b())?;
    let (text, end) = text16(at + 4)?;
    (end == b.len()).then_some((name, text))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::container::RawNode;
    use crate::layouts::Layout;

    /// A node as it lies in a file: its bytes built field by field.
    #[derive(Default, Clone)]
    pub(crate) struct B(pub Vec<u8>);

    impl B {
        pub fn zeros(mut self, n: usize) -> B {
            self.0.extend(std::iter::repeat_n(0, n));
            self
        }
        pub fn u8(mut self, v: u8) -> B {
            self.0.push(v);
            self
        }
        pub fn u32(mut self, v: u32) -> B {
            self.0.extend(v.to_le_bytes());
            self
        }
        /// A reference to a node.
        pub fn r(self, node: u32) -> B {
            self.u32(node | 0x8000_0000)
        }
        pub fn f64(mut self, v: f64) -> B {
            self.0.extend(v.to_le_bytes());
            self
        }
        pub fn text(mut self, t: &str) -> B {
            let units: Vec<u16> = t.encode_utf16().collect();
            self = self.u32(units.len() as u32);
            for u in units {
                self.0.extend(u.to_le_bytes());
            }
            self
        }
        pub fn list(mut self, kind: u16, items: &[u32]) -> B {
            self.0.extend(kind.to_le_bytes());
            self.0.extend(0x3000u16.to_le_bytes());
            self = self.u32(items.len() as u32);
            if !items.is_empty() {
                self = self.zeros(if kind == 8 { 4 } else { 8 });
            }
            items.iter().fold(self, |b, &i| b.r(i))
        }
        /// Header B of the release `l`: flags, parent and index 0.
        pub fn head(l: &Layout) -> B {
            B::default().zeros(l.head_b())
        }
    }

    /// The nodes numbered from 1 in the order given.
    pub(crate) fn nodes(of: Vec<(&str, B)>) -> Vec<RawNode> {
        let numbered = of.into_iter().enumerate();
        numbered
            .map(|(i, (type_id, b))| RawNode {
                number: i as u32 + 1,
                type_id: type_id.into(),
                data: b.0,
            })
            .collect()
    }

    fn number(value: f64) -> B {
        B::default().zeros(6).u32(99).f64(value).zeros(6)
    }

    fn two(a: u32, b: u32) -> B {
        B::default().zeros(6).u32(99).u32(a).u32(b)
    }

    fn one(a: u32) -> B {
        B::default().zeros(6).u32(99).u32(a)
    }

    /// `(6.35 - -p7) / 2 * 3 + 1`, node by node, as the file of the issue stores `tag_width /
    /// 2 ul`: references between the nodes of a formula without the top bit, the one to the
    /// parameter with it.
    #[test]
    fn a_formula_is_read_as_a_tree() {
        let l = Layout::for_year(2016);
        let raw = nodes(vec![
            (n::FORMULA_ADD, two(2, 11)),
            (n::FORMULA_MULTIPLY, two(3, 10)),
            (n::FORMULA_DIVIDE, two(4, 9)),
            (n::FORMULA_GROUP, one(5)),
            (n::FORMULA_SUBTRACT, two(6, 7)),
            (n::FORMULA_NUMBER, number(6.35)),
            (n::FORMULA_NEGATE, one(8)),
            (n::FORMULA_PARAMETER, B::default().zeros(6).u32(99).r(77)),
            (n::FORMULA_NUMBER, number(2.0)),
            (n::FORMULA_NUMBER, number(3.0)),
            (n::FORMULA_NUMBER, number(1.0)),
            // a function, and a number of the length an old release writes
            ("f8a77a03", B::default().zeros(34)),
            (n::FORMULA_NUMBER, number(1.0).zeros(4)),
            (n::FORMULA_ADD, two(9, 12)),
        ]);
        let m = Model::new(&raw, &l);
        let tree = read(&m, 1).unwrap();
        assert_eq!(tree.parameters(), [77]);
        let mut leaf = |f: &Formula| match f {
            Formula::Number { value, unit: 99 } => Some(Written::leaf(*value, 0, 0, exact(*value))),
            Formula::Parameter(77) => Some(Written::leaf(0.65, 0, 0, "p7".into())),
            _ => None,
        };
        let w = write(&tree, &mut leaf).unwrap();
        assert_eq!(w.text, "(6.35 - (-p7)) / 2 * 3 + 1");
        assert!((w.value - 11.5).abs() < 1e-12);
        // what is not read makes the whole formula unread
        assert_eq!(read(&m, 12), None);
        assert_eq!(read(&m, 13), None);
        assert_eq!(read(&m, 14), None);
        assert_eq!(read(&m, 99), None);
    }

    /// A number whose unit number stands for its power of length.
    fn leaf(value: f64, length: i32) -> Formula {
        Formula::Number {
            value,
            unit: (length + 10) as u32,
        }
    }

    fn said(f: &Formula) -> Option<Written> {
        write(f, &mut |f| match f {
            Formula::Number { value, unit } => Some(Written::leaf(
                *value,
                *unit as i32 - 10,
                0,
                exact(*value),
            )),
            _ => None,
        })
    }

    fn op(op: char, a: Formula, b: Formula) -> Formula {
        Formula::Binary(op, Box::new(a), Box::new(b))
    }

    #[test]
    fn brackets_keep_the_order_of_the_operations() {
        let n = |v: f64| leaf(v, 0);
        let text = |f: &Formula| said(f).map(|w| (w.text, w.value));
        assert_eq!(text(&op('-', n(8.0), op('-', n(4.0), n(1.0)))), Some(("8 - (4 - 1)".into(), 5.0)));
        assert_eq!(text(&op('-', op('-', n(8.0), n(4.0)), n(1.0))), Some(("8 - 4 - 1".into(), 3.0)));
        assert_eq!(text(&op('*', op('+', n(1.0), n(2.0)), n(3.0))), Some(("(1 + 2) * 3".into(), 9.0)));
        assert_eq!(text(&op('+', n(1.0), op('*', n(2.0), n(3.0)))), Some(("1 + 2 * 3".into(), 7.0)));
        assert_eq!(text(&op('/', n(8.0), op('*', n(2.0), n(2.0)))), Some(("8 / (2 * 2)".into(), 2.0)));
        assert_eq!(text(&op('/', op('/', n(8.0), n(2.0)), n(2.0))), Some(("8 / 2 / 2".into(), 2.0)));
        assert_eq!(text(&op('*', n(2.0), n(-3.0))), Some(("2 * (-3)".into(), -6.0)));
        assert_eq!(
            text(&Formula::Negative(Box::new(n(-3.0)))),
            Some(("-(-3)".into(), 3.0))
        );
        assert_eq!(
            text(&op('*', Formula::Negative(Box::new(op('+', n(1.0), n(2.0)))), n(2.0))),
            Some(("-(1 + 2) * 2".into(), -6.0))
        );
    }

    #[test]
    fn only_like_things_add_and_nothing_divides_by_zero() {
        let (mm, plain) = (|v: f64| leaf(v, 1), |v: f64| leaf(v, 0));
        assert_eq!(said(&op('+', mm(1.0), plain(2.0))), None);
        assert_eq!(said(&op('-', plain(1.0), mm(2.0))), None);
        assert_eq!(said(&op('/', mm(1.0), plain(0.0))), None);
        let area = said(&op('*', mm(2.0), mm(3.0))).unwrap();
        assert_eq!((area.length, area.value), (2, 6.0));
        let ratio = said(&op('/', mm(3.0), mm(2.0))).unwrap();
        assert_eq!((ratio.length, ratio.value), (0, 1.5));
        let length = said(&op('+', mm(1.0), op('/', mm(3.0), plain(2.0)))).unwrap();
        assert_eq!((length.length, length.value), (1, 2.5));
    }

    #[test]
    fn a_number_is_written_so_that_it_reads_back() {
        for v in [0.1 + 0.2, 1.0 / 3.0, 63.5, -0.0, 1e-12, 123456789.125] {
            assert_eq!(exact(v).parse::<f64>().unwrap(), v);
        }
        assert_eq!(exact(-0.0), "0");
        assert_eq!(exact(63.5), "63.5");
    }

    #[test]
    fn a_text_parameter_is_a_name_and_a_text() {
        for year in [2016, 2019, 2022, 2026] {
            let l = Layout::for_year(year);
            let raw = nodes(vec![
                (n::TEXT_PARAMETER, B::head(&l).text("JOBNUM").u32(0).text("F-6802")),
                (n::TEXT_PARAMETER, B::head(&l).text("Finish1_Comment").u32(1).text("")),
                (n::TEXT_PARAMETER, B::head(&l).text("N").u32(0).text("é \"x\"").u8(0)),
                (n::TEXT_PARAMETER, B::head(&l).text("N").u32(0).u32(7).zeros(4)),
            ]);
            let m = Model::new(&raw, &l);
            assert_eq!(text_parameter(&m, 1), Some(("JOBNUM".into(), "F-6802".into())), "{year}");
            assert_eq!(text_parameter(&m, 2), Some(("Finish1_Comment".into(), String::new())));
            // bytes after the text, a text longer than the node
            assert_eq!(text_parameter(&m, 3), None);
            assert_eq!(text_parameter(&m, 4), None);
        }
    }

    fn fixture(name: &str) -> crate::model::Part {
        let path = format!("{}/../../tests/fixtures/{name}.ipt", env!("CARGO_MANIFEST_DIR"));
        crate::import(&std::fs::read(path).unwrap(), None).unwrap()
    }

    /// Formulas of the fixtures: a difference of two lengths, a length over a number, a
    /// parameter times a number. Each comes to the value the file has.
    #[test]
    fn the_formulas_of_the_fixtures_are_carried_over() {
        let expression = |part: &crate::model::Part, name: &str| {
            let p = part.parameters.iter().find(|p| p.name == name).unwrap();
            assert!(!p.literal, "{name}");
            p.expression.clone()
        };
        let verbinder = fixture("verbinder");
        assert_eq!(expression(&verbinder, "d2"), "350 mm - 20 mm");
        let bar = fixture("bar");
        assert_eq!(expression(&bar, "d239"), "500 mm / 2");
        assert_eq!(expression(&bar, "d242"), "Biacromia_Breadth * 1.46");
        assert_eq!(expression(&bar, "d2846"), "d249 * 1.5");
        // a parameter comes after the one its formula names
        let at = |name: &str| bar.parameters.iter().position(|p| p.name == name).unwrap();
        assert!(at("Biacromia_Breadth") < at("d242") && at("d249") < at("d2846"));
        for part in [&verbinder, &bar] {
            assert!(part.losses.iter().all(|l| l.code != "param-formula"));
        }
    }
}
