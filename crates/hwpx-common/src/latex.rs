//! LaTeX(시험 문항에서 쓰는 부분 집합) → 한컴 수식 스크립트 변환.
//!
//! 지원: 분수(`\frac` `\dfrac` `\tfrac`), 근호(`\sqrt`, `\sqrt[n]`), 위·아래 첨자와 왼쪽 첨자(`{}^{4}_{2}`),
//! 바른 글꼴(`\mathrm` `\text` `\rm`), 장식(`\overline` `\bar` `\vec` `\hat` `\dot`), 그리스 문자,
//! 관계·화살표·연산 기호, 괄호 크기 맞춤(`\left` `\right`), 간격(`\,` `\;` `\quad` `~`), 도(`^\circ`, `\degree`).
//! 모르는 명령은 이름 그대로 남기고 `unknown`에 모은다.

use std::fmt::Write;

#[derive(Debug, Clone, PartialEq)]
pub struct Converted {
    pub script: String,
    pub unknown: Vec<String>,
}

pub fn to_hancom(latex: &str) -> Converted {
    let mut p = P { s: latex.chars().collect(), i: 0, unknown: Vec::new() };
    let body = p.seq(None);
    Converted { script: tidy(&body), unknown: p.unknown }
}

struct P {
    s: Vec<char>,
    i: usize,
    unknown: Vec<String>,
}

/// 도(°): 위첨자로 붙인 바른 글꼴 기호가 수능 문제지와 가장 비슷하다. `DEG`는 숫자와 떨어져 보인다.
const DEGREE: &str = r#"^{rm "°" it}"#;

const GREEK: &[&str] = &[
    "alpha",
    "beta",
    "gamma",
    "delta",
    "epsilon",
    "varepsilon",
    "zeta",
    "eta",
    "theta",
    "vartheta",
    "iota",
    "kappa",
    "lambda",
    "mu",
    "nu",
    "xi",
    "pi",
    "rho",
    "sigma",
    "tau",
    "upsilon",
    "phi",
    "varphi",
    "chi",
    "psi",
    "omega",
];

fn symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "times" => "times",
        "cdot" => "cdot",
        "div" => "div",
        "pm" => "+-",
        "mp" => "-+",
        "le" | "leq" => "<=",
        "ge" | "geq" => ">=",
        "ne" | "neq" => "!=",
        "approx" => "approx",
        "sim" => "sim",
        "simeq" => "simeq",
        "equiv" => "equiv",
        "propto" => "prop",
        "to" | "rightarrow" => "->",
        "leftarrow" | "gets" => "<-",
        "Rightarrow" => "=>",
        "Leftarrow" => "<=",
        "leftrightarrow" => "<->",
        "Leftrightarrow" => "<=>",
        "infty" => "inf",
        "partial" => "partial",
        "nabla" => "nabla",
        "circ" => "circ",
        "degree" => DEGREE,
        "angle" => "angle",
        "triangle" => "triangle",
        "perp" => "bot",
        "parallel" => "parallel",
        "therefore" => "therefore",
        "because" => "because",
        "cdots" => "cdots",
        "ldots" | "dots" => "cdots",
        "hbar" => "hbar",
        "ell" => "ell",
        "sum" => "sum",
        "prod" => "prod",
        "int" => "int",
        "oint" => "oint",
        "lim" => "lim",
        "sin" | "cos" | "tan" | "log" | "ln" | "exp" | "max" | "min" => return None, // 함수명은 아래에서
        _ => return None,
    })
}

impl P {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }
    fn eat_ws(&mut self) {
        while matches!(self.peek(), Some(c) if c.is_whitespace()) {
            self.i += 1;
        }
    }

    /// `end`(닫는 괄호 문자)가 나올 때까지 이어 읽는다.
    fn seq(&mut self, end: Option<char>) -> String {
        let mut out = String::new();
        loop {
            self.eat_ws();
            let Some(c) = self.peek() else { break };
            if Some(c) == end {
                self.i += 1;
                break;
            }
            if c == '}' && end.is_none() {
                self.i += 1; // 짝 없는 닫는 괄호는 버린다
                continue;
            }
            let atom = self.atom();
            out.push(' ');
            out.push_str(&atom);
            // 첨자
            loop {
                self.eat_ws();
                match self.peek() {
                    Some('_') => {
                        self.i += 1;
                        let a = self.arg_raw();
                        write!(out, " _{{{a}}}").unwrap();
                    }
                    Some('^') => {
                        self.i += 1;
                        let a = self.arg_raw();
                        if a.trim() == "circ" {
                            out.push(' ');
                            out.push_str(DEGREE);
                        } else {
                            write!(out, " ^{{{a}}}").unwrap();
                        }
                    }
                    _ => break,
                }
            }
        }
        out
    }

    /// 인자 하나: `{...}` 묶음이면 내용, 아니면 한 글자/명령.
    fn arg_raw(&mut self) -> String {
        self.eat_ws();
        match self.peek() {
            Some('{') => {
                self.i += 1;
                tidy(&self.seq(Some('}')))
            }
            Some(_) => tidy(&self.atom()),
            None => String::new(),
        }
    }

    fn arg(&mut self) -> String {
        format!("{{{}}}", self.arg_raw())
    }

    /// `[...]` 선택 인자
    fn opt(&mut self) -> Option<String> {
        self.eat_ws();
        if self.peek() == Some('[') {
            self.i += 1;
            let mut depth = 0;
            let start = self.i;
            while let Some(c) = self.peek() {
                if c == '{' {
                    depth += 1;
                } else if c == '}' {
                    depth -= 1;
                } else if c == ']' && depth == 0 {
                    break;
                }
                self.i += 1;
            }
            let inner: String = self.s[start..self.i].iter().collect();
            self.i += 1;
            return Some(to_hancom(&inner).script);
        }
        None
    }

    /// 글자 그대로(바른 글꼴 내용 등)
    fn raw_text_arg(&mut self) -> String {
        self.eat_ws();
        if self.peek() != Some('{') {
            return self.atom();
        }
        self.i += 1;
        let mut depth = 1;
        let start = self.i;
        while let Some(c) = self.peek() {
            if c == '{' {
                depth += 1;
            } else if c == '}' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            self.i += 1;
        }
        let inner: String = self.s[start..self.i].iter().collect();
        self.i += 1;
        inner
    }

    fn atom(&mut self) -> String {
        let c = self.peek().unwrap();
        match c {
            '{' => {
                self.i += 1;
                format!("{{{}}}", tidy(&self.seq(Some('}'))))
            }
            '\\' => self.command(),
            '~' => {
                self.i += 1;
                "~".into()
            }
            '-' if self.s.get(self.i + 1) == Some(&'>') => {
                self.i += 2;
                "->".into()
            }
            '<' | '>' | '=' | '+' | '-' | '(' | ')' | '[' | ']' | ',' | ';' | ':' | '!' | '|' | '/' | '*' => {
                self.i += 1;
                if c == '<' && self.peek() == Some('=') {
                    self.i += 1;
                    return "<=".into();
                }
                if c == '>' && self.peek() == Some('=') {
                    self.i += 1;
                    return ">=".into();
                }
                // 한컴 수식에서 < > 는 그대로 쓴다
                c.to_string()
            }
            d if d.is_ascii_digit() || d == '.' => {
                let mut n = String::new();
                while let Some(x) = self.peek() {
                    if x.is_ascii_digit() || x == '.' {
                        n.push(x);
                        self.i += 1;
                    } else {
                        break;
                    }
                }
                n
            }
            _ => {
                self.i += 1;
                if c.is_ascii_alphabetic() {
                    c.to_string()
                } else if c == '°' {
                    DEGREE.into()
                } else if c == '−' {
                    "-".into()
                } else {
                    // 한글 등은 따옴표로 감싼 글자
                    let mut t = c.to_string();
                    while let Some(x) = self.peek() {
                        if !x.is_ascii() && x != '°' && x != '−' && !x.is_whitespace() {
                            t.push(x);
                            self.i += 1;
                        } else {
                            break;
                        }
                    }
                    format!("\"{t}\"")
                }
            }
        }
    }

    fn command(&mut self) -> String {
        self.i += 1; // '\'
        let Some(c) = self.peek() else { return String::new() };
        if !c.is_ascii_alphabetic() {
            self.i += 1;
            return match c {
                ',' | ':' | '>' => "`".into(),
                ';' => "~".into(),
                '!' => String::new(),
                ' ' => "~".into(),
                '{' => "lbrace".into(),
                '}' => "rbrace".into(),
                '%' => "%".into(),
                '\\' => "#".into(),
                _ => c.to_string(),
            };
        }
        let mut name = String::new();
        while let Some(x) = self.peek() {
            if x.is_ascii_alphabetic() {
                name.push(x);
                self.i += 1;
            } else {
                break;
            }
        }
        match name.as_str() {
            "frac" | "dfrac" | "tfrac" => {
                let a = self.arg();
                let b = self.arg();
                format!("{a} over {b}")
            }
            "sqrt" => match self.opt() {
                Some(n) => {
                    let x = self.arg();
                    format!("root {{{n}}} of {x}")
                }
                None => format!("sqrt {}", self.arg()),
            },
            "mathrm" | "text" | "textrm" | "operatorname" | "mathup" => {
                let inner = self.raw_text_arg();
                rm_group(&inner)
            }
            "mathit" | "textit" => format!("it {}", self.arg()),
            "mathbf" | "textbf" | "boldsymbol" | "bm" => format!("bold {}", self.arg()),
            "rm" => "rm".into(),
            "overline" | "bar" => format!("bar {}", self.arg()),
            "underline" => format!("under {}", self.arg()),
            "vec" | "overrightarrow" => format!("vec {}", self.arg()),
            "hat" | "widehat" => format!("hat {}", self.arg()),
            "tilde" | "widetilde" => format!("tilde {}", self.arg()),
            "dot" => format!("dot {}", self.arg()),
            "ddot" => format!("ddot {}", self.arg()),
            "left" | "right" => {
                self.eat_ws();
                let d = self.peek().unwrap_or('.');
                self.i += 1;
                let d = match d {
                    '.' => String::new(),
                    '\\' => {
                        let mut n = String::new();
                        while let Some(x) = self.peek() {
                            if x.is_ascii_alphabetic() || x == '{' || x == '}' {
                                n.push(x);
                                self.i += 1;
                                if x == '{' || x == '}' {
                                    break;
                                }
                            } else {
                                break;
                            }
                        }
                        match n.as_str() {
                            "{" => "lbrace".into(),
                            "}" => "rbrace".into(),
                            "langle" => "<".into(),
                            "rangle" => ">".into(),
                            _ => n,
                        }
                    }
                    x => x.to_string(),
                };
                format!("{} {}", if name == "left" { "LEFT" } else { "RIGHT" }, d)
            }
            "quad" => "~~".into(),
            "qquad" => "~~~~".into(),
            "sin" | "cos" | "tan" | "log" | "ln" | "exp" | "max" | "min" | "sec" | "csc" | "cot" => name.clone(),
            "Delta" | "Gamma" | "Theta" | "Lambda" | "Xi" | "Pi" | "Sigma" | "Phi" | "Psi" | "Omega" | "Upsilon" => {
                name.to_uppercase()
            }
            n if GREEK.contains(&n) => n.to_string(),
            n => match symbol(n) {
                Some(s) => s.to_string(),
                None => {
                    if !self.unknown.contains(&name) {
                        self.unknown.push(name.clone());
                    }
                    name.clone()
                }
            },
        }
    }
}

/// 바른 글꼴 묶음. 안의 공백은 한컴 공백(~)으로, 한글은 따옴표로.
/// 한컴 수식의 `rm`은 중괄호 밖으로 이어지므로 끝에 `it`로 기울임을 되돌린다.
fn rm_group(inner: &str) -> String {
    let inner = inner.trim();
    if inner.is_empty() {
        return "{}".into();
    }
    let mut parts = Vec::new();
    for w in inner.split_whitespace() {
        if w.is_ascii() {
            parts.push(w.to_string());
        } else {
            parts.push(format!("\"{w}\""));
        }
    }
    format!("rm {} it", parts.join(" ~ "))
}

/// 공백 정리
fn tidy(s: &str) -> String {
    let mut out = s.split_whitespace().collect::<Vec<_>>().join(" ");
    for (a, b) in [("{ ", "{"), (" }", "}")] {
        while out.contains(a) {
            out = out.replace(a, b);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::to_hancom;
    fn h(s: &str) -> String {
        to_hancom(s).script
    }
    #[test]
    fn basics() {
        assert_eq!(h(r"\frac{3}{5}p"), "{3} over {5} p");
        assert_eq!(h(r"h_0"), "h _{0}");
        assert_eq!(h(r"v_\mathrm{A}"), "v _{rm A it}");
        assert_eq!(h(r"4\sqrt{2}I_0"), "4 sqrt {2} I _{0}");
        assert_eq!(h(r"\overline{\mathrm{PQ}}"), "bar {rm PQ it}");
        assert_eq!(h(r"{}^{4}_{2}\mathrm{He}"), "{} ^{4} _{2} rm He it");
        assert_eq!(h(r"\theta_1 > \theta_2"), "theta _{1} > theta _{2}");
        assert_eq!(h(r"1550\,\mathrm{nm}"), "1550 ` rm nm it");
        assert_eq!(h(r"-13.6"), "- 13.6");
        assert_eq!(h(r"\mathrm{A} \to \mathrm{B}"), "rm A it -> rm B it");
        assert_eq!(h(r"60^\circ"), r#"60 ^{rm "°" it}"#);
        assert_eq!(h("60°"), r#"60 ^{rm "°" it}"#);
        assert_eq!(h(r"\frac{d}{0.9c}"), "{d} over {0.9 c}");
        assert_eq!(h(r"\sqrt[3]{x}"), "root {3} of {x}");
        assert_eq!(h(r"\left( \frac{a}{b} \right)"), "LEFT ( {a} over {b} RIGHT )");
        assert_eq!(h(r"+x\text{방향}"), r#"+ x rm "방향" it"#);
        assert_eq!(h(r"\Delta E"), "DELTA E");
    }
    #[test]
    fn unknown_reported() {
        let c = to_hancom(r"\foo x");
        assert_eq!(c.unknown, vec!["foo".to_string()]);
    }
}
