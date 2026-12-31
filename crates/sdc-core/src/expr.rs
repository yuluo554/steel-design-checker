//! Whitelisted AST expression parser and evaluator (mirrors sdc.engine.expr).
//! No eval: only numeric constants, identifiers, + - * / **, unary +/-, parens,
//! and the seven whitelisted functions.

use crate::util::{py_format, py_repr_list_str, PyFmt, Res, SdcError};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub enum Expr {
    Num(f64),
    Name(String),
    Unary(String, Box<Expr>),
    Binary(String, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

#[derive(Debug, Clone)]
pub struct FormulaPlan {
    pub kind: String, // derivation | check
    pub target: Option<String>,
    pub op: Option<String>,
    pub left: Expr,
    pub right: Option<Expr>,
    pub names: Vec<String>,
}

pub const FUNCTIONS: &[&str] = &["abs", "exp", "ln", "log10", "max", "min", "sqrt"];
const NON_ASSIGN_TOKENS: &[&str] = &["<=", ">=", "==", "!=", "<", ">", "+=", "-=", "*=", "/="];

fn expr_err(where_: &str, msg: String) -> SdcError {
    SdcError::degraded(format!("{}：{}", where_, msg))
}

fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_alphanumeric() || c == '_')
}

struct Parser<'a> {
    s: &'a [u8],
    text: &'a str,
    pos: usize,
    where_: &'a str,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str, where_: &'a str) -> Self {
        Parser {
            s: text.as_bytes(),
            text,
            pos: 0,
            where_,
        }
    }
    fn skip_ws(&mut self) {
        while self.pos < self.s.len() && self.s[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.s.get(self.pos).copied()
    }
    fn eat(&mut self, b: u8) -> bool {
        if self.peek() == Some(b) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn fail<T>(&self, msg: &str) -> Res<T> {
        Err(expr_err(
            self.where_,
            format!("式体无法按表达式解析（{}）：{}", msg, self.text),
        ))
    }
    fn parse_expr(&mut self) -> Res<Expr> {
        self.parse_compare()
    }
    fn parse_compare(&mut self) -> Res<Expr> {
        let left = self.parse_add()?;
        let p = self.peek();
        if p == Some(b'<') || p == Some(b'>') {
            let op = if self.s[self.pos] == b'<' {
                self.pos += 1;
                if self.pos < self.s.len() && self.s[self.pos] == b'=' {
                    self.pos += 1;
                    "<="
                } else {
                    return self.fail("比较符只允许 <= 与 >=（严格不等无容差语义）");
                }
            } else {
                self.pos += 1;
                if self.pos < self.s.len() && self.s[self.pos] == b'=' {
                    self.pos += 1;
                    ">="
                } else {
                    return self.fail("比较符只允许 <= 与 >=（严格不等无容差语义）");
                }
            };
            let right = self.parse_add()?;
            let q = self.peek();
            if q == Some(b'<') || q == Some(b'>') {
                return self.fail("只接受两端比较式，链式比较请拆成多条公式");
            }
            return Ok(Expr::Binary(
                op.to_string(),
                Box::new(left),
                Box::new(right),
            ));
        }
        if p == Some(b'=') {
            return self.fail("invalid syntax");
        }
        Ok(left)
    }
    fn parse_add(&mut self) -> Res<Expr> {
        let mut node = self.parse_mul()?;
        loop {
            match self.peek() {
                Some(b'+') => {
                    self.pos += 1;
                    let r = self.parse_mul()?;
                    node = Expr::Binary("+".into(), Box::new(node), Box::new(r));
                }
                Some(b'-') => {
                    self.pos += 1;
                    let r = self.parse_mul()?;
                    node = Expr::Binary("-".into(), Box::new(node), Box::new(r));
                }
                _ => break,
            }
        }
        Ok(node)
    }
    fn parse_mul(&mut self) -> Res<Expr> {
        let mut node = self.parse_unary()?;
        loop {
            match self.peek() {
                Some(b'*') => {
                    self.pos += 1;
                    let r = self.parse_unary()?;
                    node = Expr::Binary("*".into(), Box::new(node), Box::new(r));
                }
                Some(b'/') => {
                    self.pos += 1;
                    let r = self.parse_unary()?;
                    node = Expr::Binary("/".into(), Box::new(node), Box::new(r));
                }
                _ => break,
            }
        }
        Ok(node)
    }
    fn parse_unary(&mut self) -> Res<Expr> {
        match self.peek() {
            Some(b'+') => {
                self.pos += 1;
                Ok(Expr::Unary("+".into(), Box::new(self.parse_unary()?)))
            }
            Some(b'-') => {
                self.pos += 1;
                Ok(Expr::Unary("-".into(), Box::new(self.parse_unary()?)))
            }
            _ => self.parse_power(),
        }
    }
    fn parse_power(&mut self) -> Res<Expr> {
        let base = self.parse_atom()?;
        self.skip_ws();
        if self.pos + 1 < self.s.len() && self.s[self.pos] == b'*' && self.s[self.pos + 1] == b'*' {
            self.pos += 2;
            let exp = self.parse_unary()?; // ** is right-associative, binds tighter than unary on the right
            return Ok(Expr::Binary("**".into(), Box::new(base), Box::new(exp)));
        }
        Ok(base)
    }
    fn parse_atom(&mut self) -> Res<Expr> {
        match self.peek() {
            None => self.fail("unexpected EOF"),
            Some(b'(') => {
                self.pos += 1;
                let inner = self.parse_expr()?;
                if !self.eat(b')') {
                    return self.fail("'(' 未闭合");
                }
                Ok(inner)
            }
            Some(c) if c.is_ascii_digit() || c == b'.' => {
                let start = self.pos;
                while self.pos < self.s.len()
                    && (self.s[self.pos].is_ascii_digit() || self.s[self.pos] == b'.')
                {
                    self.pos += 1;
                }
                if self.pos < self.s.len() && (self.s[self.pos] == b'e' || self.s[self.pos] == b'E')
                {
                    let save = self.pos;
                    self.pos += 1;
                    if self.pos < self.s.len()
                        && (self.s[self.pos] == b'+' || self.s[self.pos] == b'-')
                    {
                        self.pos += 1;
                    }
                    if self.pos < self.s.len() && self.s[self.pos].is_ascii_digit() {
                        while self.pos < self.s.len() && self.s[self.pos].is_ascii_digit() {
                            self.pos += 1;
                        }
                    } else {
                        self.pos = save;
                    }
                }
                let text = std::str::from_utf8(&self.s[start..self.pos]).unwrap_or("");
                match text.parse::<f64>() {
                    Ok(v) => Ok(Expr::Num(v)),
                    Err(_) => self.fail("非法数字"),
                }
            }
            Some(c) if c.is_ascii_alphabetic() || c == b'_' => {
                let start = self.pos;
                while self.pos < self.s.len()
                    && (self.s[self.pos].is_ascii_alphanumeric() || self.s[self.pos] == b'_')
                {
                    self.pos += 1;
                }
                let name = String::from_utf8_lossy(&self.s[start..self.pos]).into_owned();
                if self.pos < self.s.len() && self.s[self.pos] == b'(' {
                    self.pos += 1;
                    let mut args = Vec::new();
                    if self.peek() != Some(b')') {
                        loop {
                            args.push(self.parse_expr()?);
                            if !self.eat(b',') {
                                break;
                            }
                        }
                    }
                    if !self.eat(b')') {
                        return self.fail("'(' 未闭合");
                    }
                    return Ok(Expr::Call(name, args));
                }
                Ok(Expr::Name(name))
            }
            Some(_) => self.fail("invalid syntax"),
        }
    }
    fn finish(&mut self, node: Expr) -> Res<Expr> {
        if self.peek().is_some() {
            return self.fail("尾部多余内容");
        }
        Ok(node)
    }
}

fn free_names(node: &Expr) -> Vec<String> {
    fn visit(node: &Expr, set: &mut BTreeSet<String>) {
        match node {
            Expr::Name(n) => {
                if n != "pi" {
                    set.insert(n.clone());
                }
            }
            Expr::Unary(_, x) => visit(x, set),
            Expr::Binary(_, a, b) => {
                visit(a, set);
                visit(b, set);
            }
            Expr::Call(_, args) => {
                for a in args {
                    visit(a, set);
                }
            }
            Expr::Num(_) => {}
        }
    }
    let mut set = BTreeSet::new();
    visit(node, &mut set);
    set.into_iter().collect()
}

fn has_statement_syntax(expr: &str) -> bool {
    expr.contains(';')
        || expr.contains('\n')
        || expr.starts_with("lambda ")
        || expr.contains(" for ")
        || expr.contains("import ")
}

pub fn parse_pure(expr: &str, where_: &str) -> Res<(Expr, Vec<String>)> {
    if expr.trim().is_empty() {
        return Err(expr_err(
            where_,
            "expr 为空或非字符串，拒绝按默认值计算".into(),
        ));
    }
    if has_statement_syntax(expr) {
        return Err(expr_err(
            where_,
            format!("式体无法按表达式解析（不允许写语句）：{}", expr),
        ));
    }
    let mut p = Parser::new(expr, where_);
    let node = p.parse_expr()?;
    if let Expr::Binary(op, _, _) = &node {
        if op == "<=" || op == ">=" {
            return Err(expr_err(
                where_,
                format!("这里要的是表达式，不能带比较符（判定交给验算式）：{}", expr),
            ));
        }
    }
    let node = p.finish(node)?;
    let names = free_names(&node);
    Ok((node, names))
}

pub fn parse_expression(expr: &str, where_: &str) -> Res<(Expr, Vec<String>)> {
    parse_pure(expr, where_)
}

fn split_assignment(expr: &str) -> Res<Option<(String, String)>> {
    for token in NON_ASSIGN_TOKENS {
        if expr.contains(token) {
            return Ok(None);
        }
    }
    let parts: Vec<&str> = expr.split('=').collect();
    if parts.len() != 2 {
        return Ok(None);
    }
    let target = parts[0].trim();
    let rhs = parts[1].trim();
    if target.is_empty() || rhs.is_empty() {
        return Err(SdcError::degraded(format!("派生式两端不完整：{}", expr)));
    }
    if !is_identifier(target) {
        return Err(SdcError::degraded(format!(
            "派生式左端必须是单个符号：{}",
            expr
        )));
    }
    Ok(Some((target.to_string(), rhs.to_string())))
}

pub fn build_plan(expr: &str, where_: &str) -> Res<FormulaPlan> {
    if expr.trim().is_empty() {
        return Err(expr_err(
            where_,
            "expr 为空或非字符串，拒绝按默认值计算".into(),
        ));
    }
    if let Some((target, rhs)) = split_assignment(expr)? {
        if FUNCTIONS.contains(&target.as_str()) || target == "pi" {
            return Err(expr_err(
                where_,
                format!("派生目标 {} 与保留常量/函数同名", target),
            ));
        }
        let (node, names) = parse_pure(&rhs, where_)?;
        return Ok(FormulaPlan {
            kind: "derivation".into(),
            target: Some(target),
            op: None,
            left: node,
            right: None,
            names,
        });
    }
    if has_statement_syntax(expr) {
        return Err(expr_err(
            where_,
            format!("式体无法按表达式解析（不允许写语句）：{}", expr),
        ));
    }
    let mut p = Parser::new(expr, where_);
    let node = p.parse_expr()?;
    let node = p.finish(node)?;
    if let Expr::Binary(op, left, right) = node {
        if op == "<=" || op == ">=" {
            let (demand, capacity, op_text): (Expr, Expr, &str) = if op == "<=" {
                (*left, *right, "<=")
            } else {
                (*right, *left, ">=")
            };
            let mut set = BTreeSet::new();
            fn visit(node: &Expr, set: &mut BTreeSet<String>) {
                match node {
                    Expr::Name(n) => {
                        if n != "pi" {
                            set.insert(n.clone());
                        }
                    }
                    Expr::Unary(_, x) => visit(x, set),
                    Expr::Binary(_, a, b) => {
                        visit(a, set);
                        visit(b, set);
                    }
                    Expr::Call(_, args) => {
                        for a in args {
                            visit(a, set);
                        }
                    }
                    Expr::Num(_) => {}
                }
            }
            visit(&demand, &mut set);
            visit(&capacity, &mut set);
            return Ok(FormulaPlan {
                kind: "check".into(),
                target: None,
                op: Some(op_text.into()),
                left: demand,
                right: Some(capacity),
                names: set.into_iter().collect(),
            });
        }
    }
    Err(expr_err(
        where_,
        format!("式体必须是派生式（x = …）或 <=/>= 验算式：{}", expr),
    ))
}

fn eval_node(node: &Expr, env: &BTreeMap<String, f64>, where_: &str) -> Res<f64> {
    match node {
        Expr::Num(v) => Ok(*v),
        Expr::Name(name) => {
            if name == "pi" {
                return Ok(std::f64::consts::PI);
            }
            match env.get(name) {
                Some(v) => Ok(*v),
                None => Err(expr_err(
                    where_,
                    format!("符号 {} 没有值（依赖的数据或输入缺失）", name),
                )),
            }
        }
        Expr::Unary(op, inner) => {
            let v = eval_node(inner, env, where_)?;
            let out = if op == "-" { -v } else { v };
            check_finite(out, where_)
        }
        Expr::Binary(op, a, b) => {
            let left = eval_node(a, env, where_)?;
            let right = eval_node(b, env, where_)?;
            let out = match op.as_str() {
                "+" => left + right,
                "-" => left - right,
                "*" => left * right,
                "/" => {
                    if right == 0.0 {
                        return Err(expr_err(where_, "除数为 0".into()));
                    }
                    left / right
                }
                "**" => {
                    if !(-64.0..=64.0).contains(&right) {
                        return Err(expr_err(
                            where_,
                            format!(
                                "指数 {} 超出允许范围（防溢出）",
                                py_format("%r", &[&right as &dyn PyFmt])
                            ),
                        ));
                    }
                    left.powf(right)
                }
                _ => return Err(expr_err(where_, format!("不允许的运算符 {}", op))),
            };
            check_finite(out, where_)
        }
        Expr::Call(name, args) => {
            if !FUNCTIONS.contains(&name.as_str()) {
                return Err(expr_err(
                    where_,
                    format!("只允许调用白名单函数 {}", py_repr_list_str(FUNCTIONS)),
                ));
            }
            if args.is_empty() {
                return Err(expr_err(where_, format!("函数 {} 至少需要一个参数", name)));
            }
            let vals: Vec<f64> = args
                .iter()
                .map(|a| eval_node(a, env, where_))
                .collect::<Res<Vec<_>>>()?;
            let out = match name.as_str() {
                "sqrt" => {
                    if vals[0] < 0.0 {
                        return Err(expr_err(where_, "函数调用失败：math domain error".into()));
                    }
                    vals[0].sqrt()
                }
                "abs" => vals[0].abs(),
                "min" => vals.iter().copied().fold(f64::INFINITY, f64::min),
                "max" => vals.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                "exp" => vals[0].exp(),
                "ln" => {
                    if vals[0] <= 0.0 {
                        return Err(expr_err(where_, "函数调用失败：math domain error".into()));
                    }
                    vals[0].ln()
                }
                "log10" => {
                    if vals[0] <= 0.0 {
                        return Err(expr_err(where_, "函数调用失败：math domain error".into()));
                    }
                    vals[0].log10()
                }
                _ => unreachable!(),
            };
            check_finite(out, where_)
        }
    }
}

fn check_finite(v: f64, where_: &str) -> Res<f64> {
    if !v.is_finite() {
        Err(expr_err(
            where_,
            format!("结果不是有限值（{}）", py_format("%r", &[&v as &dyn PyFmt])),
        ))
    } else {
        Ok(v)
    }
}

pub fn evaluate(node: &Expr, env: &BTreeMap<String, f64>, where_: &str) -> Res<f64> {
    eval_node(node, env, where_)
}
