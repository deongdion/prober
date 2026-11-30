//! `simple` mode bodies: one Java-like statement per instruction, `move-result` folded
//! into its call and `new` folded into its constructor call. With the method's IR,
//! registers are written as variables and control flow as labeled blocks and loops
//! ([`super::flow`]); without it (or for an irreducible graph), labels on branch
//! targets and `goto`.

use std::{collections::BTreeSet, fmt::Write};

use super::{Ctx, debug_event};
use crate::codegen::notes::Note;
use crate::dex::{
    CodeItem,
    debug::Event,
    insn::{Insn, Item, Payload},
};

use std::collections::{HashMap, HashSet};

use super::flow::{Exit, Node};
use crate::ir::cfg::{Cfg, EdgeKind};

/// The text written for an instruction: its label line, comments, copies and statement.
/// Written as blocks and loops, the byte ranges `drop` go (its label, try comments, the
/// statement taking a caught exception, which the `catch` writes), and the statement
/// (`stmt`) is put in a `try` where the instruction throws to a handler.
/// A body's lines, branches, declarations and what its statements throw, as written.
type Written = (Vec<Line>, HashMap<u32, Jump>, String, Vec<Thrown>);

#[derive(Clone)]
struct Line {
    offset: u32,
    text: String,
    drop: Vec<(usize, usize)>,
    stmt: (usize, usize),
}

/// Whether expression `e` reads as one operand wherever it goes (a name, a literal not
/// negative, a call, a field or element read, `new T(..)`): no operator, cast or space
/// outside its brackets and literals.
fn primary(e: &str) -> bool {
    let Some(bare) = without_literals(e) else {
        return false;
    };
    let rest = match bare.strip_prefix("new ") {
        // An array made: an element read after it would read into its dimensions.
        Some(r) => {
            if r.find(['(', '[']).and_then(|k| r.get(k..k + 1)) != Some("(") {
                return false;
            }
            r
        }
        None => bare.as_str(),
    };
    if rest.is_empty() || rest.starts_with(['-', '(', '!', '~']) {
        return false;
    }
    let mut depth = 0i32;
    for c in rest.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ' ' | '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '!' | '~' | '<' | '>' | '='
            | '?' | ':'
                if depth == 0 =>
            {
                return false;
            }
            _ => {}
        }
    }
    depth == 0
}

/// How tightly binary operator `op` binds (as Java's precedence; higher first), for the
/// operators written with a space on each side.
fn binds(op: &str) -> Option<u8> {
    Some(match op {
        "*" | "/" | "%" => 12,
        "+" | "-" => 11,
        "<<" | ">>" | ">>>" => 10,
        "<" | ">" | "<=" | ">=" | "instanceof" => 9,
        "==" | "!=" => 8,
        "&" => 7,
        "^" => 6,
        "|" => 5,
        "&&" => 4,
        "||" => 3,
        "?" | ":" => 2,
        _ => return None,
    })
}

/// The binary operators of expression `e` outside its brackets and literals, in order.
fn top_operators(e: &str) -> Option<Vec<&'static str>> {
    const OPS: &[&str] = &[
        "*",
        "/",
        "%",
        "+",
        "-",
        "<<",
        ">>",
        ">>>",
        "<",
        ">",
        "<=",
        ">=",
        "instanceof",
        "==",
        "!=",
        "&",
        "^",
        "|",
        "&&",
        "||",
        "?",
        ":",
        // Not binary operators of an expression to bracket by: an assignment, a lambda.
        "=",
        "+=",
        "-=",
        "*=",
        "/=",
        "%=",
        "&=",
        "|=",
        "^=",
        "<<=",
        ">>=",
        ">>>=",
        "->",
    ];
    let bare = without_literals(e)?;
    let mut flat = String::new();
    let mut depth = 0i32;
    for c in bare.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ if depth == 0 => flat.push(c),
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    Some(
        flat.split(' ')
            .filter_map(|w| OPS.iter().find(|&&o| o == w).copied())
            .collect(),
    )
}

/// Whether expression `expr` needs no brackets between operators `left` and `right`
/// (each `None` where it stands alone there; see [`binds`]), as the reference
/// decompiler leaves them out: on the left of the same operator of `+`, `*`, `&` and
/// `|` (the order Java reads it in), on the right of the same `&` or `|` (the same bits
/// whatever the widths; `+` may join strings or widen, `*` widen, after it), and
/// arithmetic compared.
fn bare_between(expr: &str, left: Option<&str>, right: Option<&str>) -> bool {
    let Some(ops) = top_operators(expr) else {
        return false;
    };
    // An assignment or a lambda keeps its brackets.
    if ops.iter().any(|o| binds(o).is_none()) {
        return false;
    }
    let Some(weakest) = ops.iter().filter_map(|o| binds(o)).min() else {
        return false;
    };
    // The operator its outermost one is: the last of the weakest (they group leftward).
    let Some(root) = ops
        .iter()
        .rev()
        .find(|o| binds(o) == Some(weakest))
        .copied()
    else {
        return false;
    };
    let l = left.map_or(Some(0), binds);
    let r = right.map_or(Some(0), binds);
    let (Some(l), Some(r)) = (l, r) else {
        return false;
    };
    // The operator taking it: the tighter of the two (the left one when even).
    let (parent, on_right) = if l >= r { (left, true) } else { (right, false) };
    let Some(parent) = parent else {
        return false;
    };
    let one_op = ops.iter().all(|o| *o == root);
    let chain = parent == root
        && one_op
        && matches!(root, "+" | "*" | "&" | "|")
        && (!on_right || matches!(root, "&" | "|"));
    let compared = matches!(binds(parent), Some(8 | 9)) && weakest >= 11;
    // The order is kept: the operator taking it binds no looser than what it holds and
    // the other one no tighter than that operator (the left one taking it on a tie, as
    // operators group leftward).
    chain || compared
}

/// The binary operator (see [`binds`]) written before byte `at` of `text` and the one
/// written from byte `end`, each with a space on both sides.
fn neighbours(text: &str, at: usize, end: usize) -> (Option<&str>, Option<&str>) {
    let left = text
        .get(..at)
        .and_then(|b| b.strip_suffix(' '))
        .and_then(|b| b.rsplit_once(' '))
        .map(|(_, w)| w)
        .filter(|w| binds(w).is_some());
    let right = text
        .get(end..)
        .and_then(|a| a.strip_prefix(' '))
        .and_then(|a| a.split_once(' '))
        .map(|(w, _)| w)
        .filter(|w| binds(w).is_some());
    (left, right)
}

/// Whether every bracket of `e` (outside its literals) closes one of its kind opened
/// before it in `e`, and all close.
fn balanced(e: &str) -> bool {
    let Some(bare) = without_literals(e) else {
        return false;
    };
    let mut open = Vec::new();
    for c in bare.chars() {
        match c {
            '(' => open.push(')'),
            '[' => open.push(']'),
            '{' => open.push('}'),
            ')' | ']' | '}' if open.pop() != Some(c) => return false,
            _ => {}
        }
    }
    open.is_empty()
}

/// The two values a comparison written `e` compares and what it gives for a NaN: `a > b
/// ? 1 : a == b ? 0 : -1` (-1), `a < b ? -1 : a == b ? 0 : 1` (1), `Long.compare(a, b)`
/// (none: longs have no NaN); each may be in brackets.
fn compared(e: &str) -> Option<(String, String, Option<i8>)> {
    if let Some(args) = e
        .strip_prefix("java.lang.Long.compare(")
        .and_then(|r| r.strip_suffix(')'))
        // The last `)` closes the call (not one after it: `compare(a, b) * f()`).
        .filter(|a| balanced(a))
    {
        // The comma between the two arguments: outside brackets and literals.
        let bare = without_literals(args)?;
        if bare.len() != args.len() {
            return None;
        }
        let mut depth = 0i32;
        let mut comma = None;
        for (k, c) in bare.char_indices() {
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                ',' if depth == 0 => {
                    if comma.is_some() {
                        return None;
                    }
                    comma = Some(k);
                }
                _ => {}
            }
        }
        let k = comma?;
        let a = args.get(..k)?.trim();
        let b = args.get(k + 1..)?.trim();
        // Each goes beside a comparison: bracketed unless what it holds binds tighter.
        let operand = |x: &str| match top_operators(x) {
            Some(ops) if ops.iter().all(|o| binds(o).is_some_and(|p| p > 9)) => x.to_string(),
            _ => format!("({x})"),
        };
        return Some((operand(a), operand(b), None));
    }
    // Its brackets, when they hold it all.
    let e = e
        .strip_prefix('(')
        .and_then(|r| r.strip_suffix(')'))
        .filter(|r| balanced(r))
        .unwrap_or(e);
    let (test, rest, nan, op) = if let Some(r) = e.strip_suffix(" ? 0 : -1") {
        let (t, q) = r.split_once(" ? 1 : ")?;
        (t, q, -1, " > ")
    } else {
        let r = e.strip_suffix(" ? 0 : 1")?;
        let (t, q) = r.split_once(" ? -1 : ")?;
        (t, q, 1, " < ")
    };
    // `test` is `a op b` and `rest` `a == b`: the split where both agree.
    test.match_indices(op).find_map(|(k, _)| {
        let a = test.get(..k)?;
        let b = test.get(k + op.len()..)?;
        // Each a whole value (not `f(x` and `y)` of `f(x > y)`).
        (balanced(a) && balanced(b) && rest == format!("{a} == {b}"))
            .then(|| (a.to_string(), b.to_string(), Some(nan)))
    })
}

/// Test `t` (`if (x op 0)`) where `x` is a comparison's result (see [`compared`])
/// written as the values compared: `a op b`, or `!(a op' b)` (`op'` the opposite) where
/// the test holds for a NaN (as `op` between the values never does).
fn compared_test(t: &str) -> Option<String> {
    let inner = t.strip_prefix("if (")?.strip_suffix(')')?;
    let (x, op) = ["==", "!=", "<", ">=", ">", "<="]
        .iter()
        .find_map(|op| Some((inner.strip_suffix(&format!(" {op} 0"))?, *op)))?;
    let (a, b, nan) = compared(x)?;
    let holds = |r: i8| match op {
        "==" => r == 0,
        "!=" => r != 0,
        "<" => r < 0,
        ">=" => r >= 0,
        ">" => r > 0,
        _ => r <= 0,
    };
    let opposite = match op {
        "==" => "!=",
        "!=" => "==",
        "<" => ">=",
        ">=" => "<",
        ">" => "<=",
        _ => ">",
    };
    // A NaN makes `a op b` false but for `!=`.
    let nan_true = nan.is_some_and(holds);
    Some(if nan_true && op != "!=" {
        format!("if (!({a} {opposite} {b}))")
    } else {
        format!("if ({a} {op} {b})")
    })
}

/// Text `text` with the name at `at` (`len` bytes) replaced by expression `expr`,
/// grouped unless it is [`primary`], stands alone there (a statement's whole value, an
/// argument, an index, a condition) or goes between operators without brackets (see
/// [`bare_between`]).
fn place(text: &str, at: usize, len: usize, expr: &str) -> Option<String> {
    let before = text.get(..at)?;
    let after = text.get(at + len..)?;
    let b = before.trim_end();
    let alone_before = b.ends_with('(')
        || b.ends_with('[')
        || b.ends_with(',')
        || b.ends_with(" =")
        || b.ends_with("return")
        || b.ends_with("throw");
    let alone_after = after.trim_start().starts_with([';', ')', ',', ']']);
    let (left, right) = neighbours(text, at, at + len);
    let between = (alone_before || left.is_some())
        && (alone_after || right.is_some())
        && bare_between(expr, left, right);
    if primary(expr) || (alone_before && alone_after) || between {
        Some(format!("{before}{expr}{after}"))
    } else {
        Some(format!("{before}({expr}){after}"))
    }
}

/// `lines` and `jumps` with each value of `plan` (in code order) written where it is
/// read: its statement `name = expr;` left out and `expr` put for the one read of
/// `name` (in the reading line's statement, or in its `if` or `switch` test). What
/// `thrown` says a statement throws, the statement it goes into throws (a test cannot
/// take a `try`: none goes into one). The variables gone; `Err` with the first value
/// whose statement or read is not so.
fn inline_lines(
    lines: &mut [Line],
    jumps: &mut HashMap<u32, Jump>,
    thrown: &mut [Thrown],
    plan: &[super::typed::Inline],
) -> Result<Vec<String>, u32> {
    let at: HashMap<u32, usize> = lines
        .iter()
        .enumerate()
        .map(|(k, l)| (l.offset, k))
        .collect();
    // A constructor's call of another and what comes before it stay as the rules
    // moving them (see `argument_prologues`) know them.
    let chain_at = lines
        .iter()
        .find(|l| {
            let t = l.text.get(l.stmt.0..l.stmt.1).unwrap_or("").trim();
            t.starts_with("super(") || t.starts_with("this(") || t.contains(".super(")
        })
        .map(|l| l.offset);
    let mut order: Vec<&super::typed::Inline> = plan.iter().collect();
    order.sort_by_key(|p| p.def_at);
    let mut gone = Vec::new();
    for p in order {
        let bad = Err(p.value);
        if chain_at.is_some_and(|c| p.use_at <= c) {
            return bad;
        }
        let (Some(&d), Some(&u)) = (at.get(&p.def_at), at.get(&p.use_at)) else {
            return bad;
        };
        if d == u {
            return bad;
        }
        // The statement writing it.
        let Some(def) = lines.get(d) else {
            return bad;
        };
        let (s0, s1) = def.stmt;
        let Some(expr) = def
            .text
            .get(s0..s1)
            .map(str::trim)
            .and_then(|t| t.strip_prefix(p.name.as_str()))
            .and_then(|t| t.strip_prefix(" = "))
            .and_then(|t| t.strip_suffix(';'))
            .map(str::to_string)
        else {
            return bad;
        };
        if expr.is_empty() || expr.contains('\n') || def.drop.iter().any(|&(a, b)| a < s1 && b > s0)
        {
            return bad;
        }
        // Its one read.
        let Some(user) = lines.get(u) else {
            return bad;
        };
        let (u0, u1) = user.stmt;
        let stmt = user.text.get(u0..u1).unwrap_or("");
        let in_stmt = reads_of(stmt, &p.name);
        let tests: Vec<&String> = match jumps.get(&p.use_at).map(|j| &j.kind) {
            Some(JumpKind::If(a, b, _)) => vec![a, b],
            Some(JumpKind::Switch(c, _)) => vec![c],
            _ => Vec::new(),
        };
        let in_tests: Vec<Vec<usize>> = tests.iter().map(|t| reads_of(t, &p.name)).collect();
        let def_s = def
            .text
            .get(s0..s1)
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let use_s = stmt.trim().to_string();
        if !in_tests.is_empty() && thrown.iter().any(|(t, _)| *t == def_s) {
            return bad;
        }
        // A constructor call on a `new` not folded: [`late_new`] finds it as written.
        if use_s.contains(".<init>(") {
            return bad;
        }
        // A branch's test is written both in its statement and apart: the same read.
        let once = if in_tests.is_empty() {
            in_stmt.len() == 1
        } else {
            in_stmt.len() <= 1 && in_tests.iter().all(|r| r.len() == 1)
        };
        if !once {
            return bad;
        }
        if let Some(&k) = in_stmt.first() {
            let Some(new) = place(stmt, k, p.name.len(), &expr) else {
                return bad;
            };
            let Some(user) = lines.get_mut(u) else {
                return bad;
            };
            let (Some(head), Some(tail)) = (user.text.get(..u0), user.text.get(u1..)) else {
                return bad;
            };
            let new_s = new.trim().to_string();
            for (t, _) in thrown.iter_mut() {
                if *t == def_s || *t == use_s {
                    *t = new_s.clone();
                }
            }
            let grown = new.len() as isize - (u1 - u0) as isize;
            user.text = format!("{head}{new}{tail}");
            user.stmt = (u0, u1.checked_add_signed(grown).ok_or(p.value)?);
            for r in &mut user.drop {
                if r.0 >= u1 {
                    r.0 = r.0.checked_add_signed(grown).ok_or(p.value)?;
                    r.1 = r.1.checked_add_signed(grown).ok_or(p.value)?;
                }
            }
        }
        if !in_tests.is_empty() {
            let Some(j) = jumps.get_mut(&p.use_at) else {
                return bad;
            };
            let put = |t: &mut String| -> Option<()> {
                let k = *reads_of(t, &p.name).first()?;
                *t = place(t, k, p.name.len(), &expr)?;
                Some(())
            };
            let done = match &mut j.kind {
                JumpKind::If(a, b, _) => put(a).and_then(|_| put(b)),
                JumpKind::Switch(c, _) => put(c),
                JumpKind::Goto => None,
            };
            if done.is_none() {
                return bad;
            }
        }
        // The statement left out.
        let Some(def) = lines.get_mut(d) else {
            return bad;
        };
        let (Some(head), Some(tail)) = (def.text.get(..s0), def.text.get(s1..)) else {
            return bad;
        };
        def.text = format!("{head}{tail}");
        def.stmt = (s0, s0);
        for r in &mut def.drop {
            if r.0 >= s1 {
                r.0 -= s1 - s0;
                r.1 -= s1 - s0;
            }
        }
        gone.push(p.name.clone());
    }
    Ok(gone)
}

/// Whether `n` can name a Java variable: a letter, `_` or `$`, then those or digits
/// (ASCII only, so no class or method name mangled past Java's rules gets in).
fn valid_name(n: &str) -> bool {
    n.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

/// Whether a local of type `ty` takes two registers.
fn is_wide(ty: Option<&str>) -> bool {
    matches!(ty, Some("long" | "double"))
}

/// The local variable table from debug events `events` (`local` reads a local's name and
/// type from their indexes): each local's register and the code units it covers. A
/// local runs from its start to the unit before its end (or before the next local
/// started, or restarted, in a register it holds: a `long` or `double` one holds the
/// register above too), or to the end of the code; a restart brings back the last local
/// its register started (and, named or not, ends what that one would). Locals without a
/// valid Java name are left out.
fn debug_locals(
    events: &[(u32, Event)],
    local: &dyn Fn(Option<u32>, Option<u32>) -> (Option<String>, Option<String>),
) -> Vec<super::typed::DebugLocal> {
    let mut locals: Vec<super::typed::DebugLocal> = Vec::new();
    let mut open: HashMap<u32, usize> = HashMap::new();
    // The last local each register started (none when its name was not valid).
    let mut last: HashMap<u32, Option<usize>> = HashMap::new();
    // Ends the open local of `reg` before `at` (one ending where it starts covers nothing).
    let close = |locals: &mut Vec<super::typed::DebugLocal>,
                 open: &mut HashMap<u32, usize>,
                 reg: u32,
                 at: u32| {
        if let Some(k) = open.remove(&reg)
            && let Some(l) = locals.get_mut(k)
        {
            if at <= l.start {
                l.start = u32::MAX;
                l.end = 0;
            } else {
                l.end = at - 1;
            }
        }
    };
    // Ends what a local (wide or not) starting in `reg` at `at` takes the place of: the
    // register's own, a wide one below holding it too, and (when wide) the one above.
    let take = |locals: &mut Vec<super::typed::DebugLocal>,
                open: &mut HashMap<u32, usize>,
                reg: u32,
                wide: bool,
                at: u32| {
        close(locals, open, reg, at);
        if let Some(below) = reg.checked_sub(1)
            && open
                .get(&below)
                .and_then(|&k| locals.get(k))
                .is_some_and(|l| is_wide(l.ty.as_deref()))
        {
            close(locals, open, below, at);
        }
        if wide {
            close(locals, open, reg.saturating_add(1), at);
        }
    };
    // Whether the last local each register started was wide (named or not).
    let mut last_wide: HashMap<u32, bool> = HashMap::new();
    for (at, ev) in events {
        match ev {
            Event::StartLocal { reg, name, ty, .. } => {
                let (name, ty) = local(*name, *ty);
                let wide = is_wide(ty.as_deref());
                take(&mut locals, &mut open, *reg, wide, *at);
                last_wide.insert(*reg, wide);
                match name.filter(|n| valid_name(n)) {
                    Some(name) => {
                        last.insert(*reg, Some(locals.len()));
                        open.insert(*reg, locals.len());
                        locals.push(super::typed::DebugLocal {
                            reg: *reg,
                            start: *at,
                            end: u32::MAX,
                            name,
                            ty,
                        });
                    }
                    None => {
                        last.insert(*reg, None);
                    }
                }
            }
            Event::EndLocal(reg) => close(&mut locals, &mut open, *reg, *at),
            Event::RestartLocal(reg) => {
                let wide = last_wide.get(reg).copied().unwrap_or(false);
                take(&mut locals, &mut open, *reg, wide, *at);
                if let Some(&Some(k)) = last.get(reg)
                    && let Some(l) = locals.get(k).cloned()
                {
                    open.insert(*reg, locals.len());
                    locals.push(super::typed::DebugLocal {
                        start: *at,
                        end: u32::MAX,
                        ..l
                    });
                }
            }
            Event::Line(_) => {}
        }
    }
    locals
}

/// A number sign Java does not take in names: superscripts, subscripts, fractions and
/// enclosed numbers (the common ones).
fn other_number(c: char) -> bool {
    matches!(c,
        '\u{b2}' | '\u{b3}' | '\u{b9}' | '\u{bc}'..='\u{be}' | '\u{2070}'..='\u{209f}'
        | '\u{2150}'..='\u{215f}' | '\u{2189}' | '\u{2460}'..='\u{24ff}'
        | '\u{2776}'..='\u{2793}' | '\u{3251}'..='\u{325f}' | '\u{3280}'..='\u{3289}'
        | '\u{32b1}'..='\u{32bf}')
}

/// A currency sign or connecting mark past ASCII (Java takes them in names).
fn java_mark(c: char) -> bool {
    // Currency signs, then connecting marks, each in code point order.
    matches!(c,
        '\u{a2}'..='\u{a5}' | '\u{58f}' | '\u{60b}' | '\u{7fe}' | '\u{7ff}' | '\u{9f2}'
        | '\u{9f3}' | '\u{9fb}' | '\u{af1}' | '\u{bf9}' | '\u{e3f}' | '\u{17db}'
        | '\u{20a0}'..='\u{20c0}' | '\u{a838}' | '\u{fdfc}' | '\u{fe69}' | '\u{ff04}'
        | '\u{ffe0}' | '\u{ffe1}' | '\u{ffe5}' | '\u{ffe6}' | '\u{11fdd}'..='\u{11fe0}'
        | '\u{1e2ff}' | '\u{1ecb0}'
        | '\u{203f}' | '\u{2040}' | '\u{2054}' | '\u{fe33}' | '\u{fe34}'
        | '\u{fe4d}'..='\u{fe4f}' | '\u{ff3f}')
}

/// A parameter's name from its type `ty`, when it has only a placeholder name (`vN`,
/// `pN`) and the type gives a valid one.
fn param_name(name: &str, ty: &str) -> Option<String> {
    let placeholder = name
        .strip_prefix('v')
        .or_else(|| name.strip_prefix('p'))
        .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()));
    let guess = name_for_type(ty);
    (placeholder && valid_name(&guess)).then_some(guess)
}

/// A name for a new object of class `shown`: a class without a name (`AnonymousClassN`)
/// by its supertype `parent` (none when it has none to name it by), others by the class.
fn name_for_new(shown: &str, parent: Option<&str>) -> Option<String> {
    let short = shown.rsplit('.').next().unwrap_or(shown);
    if short.starts_with("AnonymousClass") {
        parent.map(name_for_type)
    } else {
        Some(name_for_type(shown))
    }
}

/// Short names of common classes as variable names.
const TYPE_ALIASES: &[(&str, &str)] = &[
    ("java.lang.String", "str"),
    ("java.lang.Class", "cls"),
    ("java.lang.Throwable", "th"),
    ("java.lang.Object", "obj"),
    ("java.util.Iterator", "it"),
    ("java.util.HashMap", "map"),
    ("java.lang.Boolean", "bool"),
    ("java.lang.Short", "sh"),
    ("java.lang.Integer", "num"),
    ("java.lang.Character", "ch"),
    ("java.lang.Byte", "b"),
    ("java.lang.Float", "f"),
    ("java.lang.Long", "l"),
    ("java.lang.Double", "d"),
    ("java.lang.StringBuilder", "sb"),
    ("java.lang.Exception", "exc"),
];

/// A class's simple name made a variable name: all capitals lowered, else its first
/// letter lowered; a name already so of under three letters gets `Var` after it.
fn name_from(name: &str) -> Option<String> {
    let first = name.chars().next()?;
    if name.to_uppercase() == name && name.chars().any(char::is_alphabetic) {
        return Some(name.to_lowercase());
    }
    if first.is_uppercase() {
        let rest = name.get(first.len_utf8()..).unwrap_or("");
        return Some(format!("{}{rest}", first.to_lowercase()));
    }
    (name.chars().count() < 3).then(|| format!("{name}Var"))
}

/// A variable name for a class written `ty` (as Java writes it, outer classes by dots).
fn name_for_class(ty: &str) -> String {
    if let Some(&(_, a)) = TYPE_ALIASES.iter().find(|(t, _)| *t == ty) {
        return a.to_string();
    }
    let short = ty.rsplit('.').next().unwrap_or(ty);
    if let Some(n) = name_from(short) {
        return n;
    }
    let lower = short.to_lowercase();
    if lower == short {
        format!("{lower}Var")
    } else {
        lower
    }
}

/// A variable name for a value of type `ty`: a primitive's letter (`int` `i`, `long`
/// `j`, `boolean` `z`), an array's element name and `Arr`, a type variable lowered, a
/// class by [`name_for_class`].
pub fn name_for_type(ty: &str) -> String {
    let ty = match ty.find('<') {
        Some(k) => ty.get(..k).unwrap_or(ty),
        None => ty,
    };
    if let Some(elem) = ty.strip_suffix("[]") {
        return format!("{}Arr", name_for_type(elem.trim_end_matches("[]")));
    }
    match ty {
        "int" => "i".into(),
        "long" => "j".into(),
        "boolean" => "z".into(),
        "byte" => "b".into(),
        "short" => "s".into(),
        "char" => "c".into(),
        "float" => "f".into(),
        "double" => "d".into(),
        _ if !ty.contains('.') => ty.to_lowercase(),
        _ => name_for_class(ty),
    }
}

/// A variable name for the result of a call of method `name` of class `owner` held as
/// `ty`: what follows a `get`/`set`/`to`/`parse`/`read`/`format` prefix, `it` for an
/// iterator, the class for `getInstance` and `toString`, else the type's name and the
/// method's (a name good alone kept).
pub fn name_for_call(name: &str, owner: &str, ty: &str) -> Option<String> {
    if name == "getInstance" {
        return Some(name_for_class(owner));
    }
    match name {
        "iterator" => return Some("it".into()),
        "toString" => return Some(name_for_class(owner)),
        "forName" if owner == "java.lang.Class" => return Some("cls".into()),
        "size" | "length" | "list" | "map" | "next" => return Some(name.into()),
        _ => {}
    }
    for p in ["get", "set", "to", "parse", "read", "format"] {
        if let Some(rest) = name.strip_prefix(p) {
            return name_from(rest);
        }
    }
    let t = name_for_type(ty);
    if t.eq_ignore_ascii_case(name) {
        return Some(name.into());
    }
    let mut c = name.chars();
    let first = c.next()?;
    Some(format!("{t}{}{}", first.to_uppercase(), c.as_str()))
}

const JAVA_KEYWORDS: &[&str] = &[
    "abstract",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "final",
    "finally",
    "float",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "long",
    "native",
    "new",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "try",
    "void",
    "volatile",
    "while",
    "true",
    "false",
    "null",
    "var",
    "yield",
    "record",
    "sealed",
    "permits",
    "_",
];

/// Identifiers of `text` outside string and character literals and comments, each with
/// its byte offset and whether a `.` comes right before it (a member, not a name of the
/// body).
pub(super) fn identifiers(text: &str) -> Vec<(usize, &str, bool)> {
    // Letters, `_` and `$`, currency signs and connecting marks start a name; digits and
    // combining marks also go on one (as Java allows).
    // Circled letters count as alphabetic but are no Java letters.
    let start = |c: char| {
        (c.is_alphabetic() && !('\u{24b6}'..='\u{24e9}').contains(&c))
            || c == '_'
            || c == '$'
            || java_mark(c)
    };
    let part = |c: char| {
        start(c) || (c.is_numeric() && !other_number(c)) || ('\u{300}'..='\u{36f}').contains(&c)
    };
    let mut out = Vec::new();
    if !spend_text(text) {
        return out;
    }
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut prev = '\0';
    let mut line_comment = false;
    let mut block_comment = false;
    let mut it = text.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        let next = it.peek().map(|&(_, d)| d);
        if line_comment {
            line_comment = c != '\n';
            prev = c;
            continue;
        }
        if block_comment {
            if c == '*' && next == Some('/') {
                it.next();
                block_comment = false;
            }
            prev = ' ';
            continue;
        }
        if quote.is_none() && c == '/' && next == Some('/') {
            line_comment = true;
            continue;
        }
        if quote.is_none() && c == '/' && next == Some('*') {
            it.next();
            block_comment = true;
            continue;
        }
        if let Some(open) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == open || c == '\n' {
                quote = None;
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        } else if start(c) && !part(prev) {
            let mut end = i + c.len_utf8();
            while let Some(&(j, d)) = it.peek() {
                if !part(d) {
                    break;
                }
                end = j + d.len_utf8();
                it.next();
            }
            if let Some(w) = text.get(i..end) {
                let member =
                    text.get(..i).and_then(|h| h.trim_end().chars().next_back()) == Some('.');
                out.push((i, w, member));
            }
            prev = 'a';
            continue;
        }
        prev = c;
    }
    out
}

/// `name` made unique among `taken` (and a Java keyword never): a number after it,
/// one past the one it ends with, or 2 upward. It joins `taken`. `tried` keeps, per
/// name and first number, the number past those found taken (names only join `taken`,
/// so they stay taken).
fn unique_name(
    name: &str,
    taken: &mut HashSet<String>,
    tried: &mut HashMap<(String, u64), u64>,
) -> String {
    let free = |n: &str, taken: &HashSet<String>| !taken.contains(n) && !JAVA_KEYWORDS.contains(&n);
    if free(name, taken) {
        taken.insert(name.to_string());
        return name.to_string();
    }
    let digits = name.len() - name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let (base, mut k) = match name.split_at_checked(name.len() - digits) {
        Some((b, d)) if !d.is_empty() && !b.is_empty() => {
            (b, d.parse::<u64>().unwrap_or(1).saturating_add(1))
        }
        _ => (name, 2),
    };
    let key = (base.to_string(), k);
    k = tried.get(&key).copied().unwrap_or(k).max(k);
    loop {
        let n = format!("{base}{k}");
        // (Out of work: any, the text not used.)
        if free(&n, taken) || !spend(1) {
            taken.insert(n.clone());
            tried.insert(key, k.saturating_add(1));
            return n;
        }
        k = k.saturating_add(1);
    }
}

/// Boolean `c` (a test, as an `if` writes it) negated: `!(x)` as `x`, `!x` as `x`,
/// `a == b` as `a != b` (and back), a name or call as `!c`, otherwise `!(c)`. An order
/// is not turned (`!(a < b)` is not `a >= b` for a NaN).
fn negated(c: &str) -> String {
    if let Some(inner) = c
        .strip_prefix("!(")
        .and_then(|r| r.strip_suffix(')'))
        .filter(|r| balanced(r))
    {
        return inner.to_string();
    }
    match top_operators(c).as_deref() {
        Some([]) => {
            // `!x`: no operator binds it, so the `!` holds all of it.
            if let Some(x) = c.strip_prefix('!') {
                return x.to_string();
            }
            return format!("!{c}");
        }
        Some([op @ ("==" | "!=")]) => {
            let to = if *op == "==" { " != " } else { " == " };
            let at = c
                .match_indices(&format!(" {op} "))
                .map(|(k, _)| k)
                .find(|&k| c.get(..k).is_some_and(balanced));
            if let Some(k) = at
                && let (Some(a), Some(b)) = (c.get(..k), c.get(k + 4..))
            {
                return format!("{a}{to}{b}");
            }
        }
        _ => {}
    }
    format!("!({c})")
}

/// Test `c` (of an `if` or a loop) of booleans joined by `|` (or by `&`, with no `|`)
/// at the top, each but the first read with no effect and no throw (see
/// [`plain_test`]), and that negated: joined by `||` (or `&&`) instead (`!(a & b)` as
/// `!a || !b`). Skipping those cannot change what is done; None when `c` is no such
/// test. Fields read as [`PlainFields`] tells.
fn logical_test(c: &str, fields: &PlainFields) -> Option<String> {
    let (not, e) = match c
        .strip_prefix("!(")
        .and_then(|r| r.strip_suffix(')'))
        .filter(|r| balanced(r))
    {
        Some(inner) => (true, inner),
        None => (false, c),
    };
    let ops = top_operators(e)?;
    let op = if ops.contains(&"|") { "|" } else { "&" };
    // Operators binding no tighter than `op` (but it) leave its parts unsplit.
    let looser: &[&str] = if op == "|" {
        &["&&", "||", "?", ":"]
    } else {
        &["^", "|", "&&", "||", "?", ":"]
    };
    let joins = ops.iter().filter(|o| **o == op).count();
    if joins == 0
        || ops.iter().any(|o| {
            looser.contains(o)
                || o.ends_with('=') && !matches!(*o, "==" | "!=" | "<=" | ">=")
                || *o == "->"
        })
    {
        return None;
    }
    let sep = format!(" {op} ");
    let mut parts = Vec::new();
    let mut from = 0;
    for (k, _) in steps(e.match_indices(&sep)) {
        if e.get(..k).is_some_and(balanced)
            && let Some(part) = e.get(from..k)
        {
            parts.push(part);
            from = k + sep.len();
        }
    }
    parts.push(e.get(from..)?);
    if parts.len() != joins + 1 || !parts.iter().skip(1).all(|p| plain_test(p, fields)) {
        return None;
    }
    let and = (op == "&") != not;
    let parts: Vec<String> = parts
        .iter()
        .map(|p| if not { negated(p) } else { p.to_string() })
        .collect();
    Some(parts.join(if and { " && " } else { " || " }))
}

/// The fields of a class whose reads a test may skip: its own instance fields (`this.f`),
/// and its volatile ones by name (a static one may be written by its name alone). A
/// volatile field's read orders what other threads see, so it is not skipped; nor one
/// of `this` the class does not declare (its superclass's may be volatile).
#[derive(Debug, Default)]
pub struct PlainFields {
    pub own: std::collections::HashSet<String>,
    pub volatile: std::collections::HashSet<String>,
}

/// Whether boolean `e` reads with no effect and cannot throw: a name (not a volatile
/// field's), a field of `this` its class declares and not volatile, a literal, one of
/// those negated or in brackets, or two compared by `==`, `!=`, `<`, `>`, `<=` or `>=`.
fn plain_test(e: &str, fields: &PlainFields) -> bool {
    let atom = |a: &str| {
        let a = a.trim();
        is_name(a) && !fields.volatile.contains(a)
            || literal(a)
            || a.strip_prefix("this.").is_some_and(|f| {
                is_name(f) && fields.own.contains(f) && !fields.volatile.contains(f)
            })
    };
    let e = e.trim();
    if let Some(inner) = e
        .strip_prefix('(')
        .and_then(|r| r.strip_suffix(')'))
        .filter(|r| balanced(r))
    {
        return plain_test(inner, fields);
    }
    if let Some(x) = e.strip_prefix('!') {
        return plain_test(x, fields);
    }
    match top_operators(e).as_deref() {
        Some([]) => atom(e),
        Some([op @ ("==" | "!=" | "<" | ">" | "<=" | ">=")]) => e
            .split_once(&format!(" {op} "))
            .is_some_and(|(a, b)| atom(a) && atom(b)),
        _ => false,
    }
}

/// Method text `text` (restructure mode) with the brackets around a whole argument of a
/// call, a whole value assigned or a whole value returned left out (see [`bare_line`]).
/// Lines within a block comment are left as they are.
pub fn bare_values(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut inside = false;
    for l in steps(text.split_inclusive('\n')) {
        let was = inside;
        inside = ends_in_comment(l, inside);
        match bare_line(l).filter(|_| !was) {
            Some(n) => out.push_str(&n),
            None => out.push_str(l),
        }
    }
    out
}

/// Assignment operators, each written with a space on both sides.
const ASSIGNS: [&str; 12] = [
    " = ", " += ", " -= ", " *= ", " /= ", " %= ", " &= ", " |= ", " ^= ", " <<= ", " >>= ",
    " >>>= ",
];

/// Line `l` with each bracketed expression that is the whole of an argument (between
/// `(` or `, ` and `,` or `)`), of the value an assignment gives or of the value
/// `return` gives (then before the `;`) written without its brackets: Java has no comma
/// operator, and an assignment and `return` take any expression, so nothing there binds
/// looser than the expression's own operators (as the reference writes them). The
/// brackets of a cast (`(T) x`) or of lambda parameters are followed by more of the
/// value and stay. Literals are skipped, and nothing after a comment's start is looked
/// at. None when nothing changes.
fn bare_line(l: &str) -> Option<String> {
    let b = l.as_bytes();
    let mut open: Vec<usize> = Vec::new();
    let mut drop: Vec<usize> = Vec::new();
    let mut i = 0;
    while let Some(&c) = b.get(i) {
        match c {
            b'"' | b'\'' => loop {
                i += 1;
                match *b.get(i)? {
                    b'\\' => i += 1,
                    x if x == c => break,
                    _ => {}
                }
            },
            b'/' if matches!(b.get(i + 1), Some(b'/' | b'*')) => break,
            b'(' => open.push(i),
            b')' => {
                let o = open.pop()?;
                if i > o + 1 && whole(l, o, i) {
                    drop.extend([o, i]);
                }
            }
            _ => {}
        }
        i += 1;
    }
    if drop.is_empty() {
        return None;
    }
    drop.sort_unstable();
    let mut out = String::with_capacity(l.len());
    let mut last = 0;
    for d in drop {
        out.push_str(l.get(last..d)?);
        last = d + 1;
    }
    out.push_str(l.get(last..)?);
    Some(out)
}

/// Whether the brackets at bytes `o` and `c` of line `l` hold a whole argument, value
/// assigned or value returned (see [`bare_line`]).
fn whole(l: &str, o: usize, c: usize) -> bool {
    let (Some(before), Some(after)) = (l.get(..o), l.get(c + 1..)) else {
        return false;
    };
    let arg_start = before.ends_with('(') || before.ends_with(", ");
    let arg_end = after.starts_with(')') || after.starts_with(',');
    let value = after.trim_end() == ";"
        && (ASSIGNS.iter().any(|a| before.ends_with(a))
            || before == "return "
            || before.ends_with(" return "));
    (arg_start && arg_end) || value
}

/// Method text `text` (restructure mode) with the tests of its `if`s and loops of
/// booleans joined by `&` or `|` joined by `&&` or `||` (see [`logical_test`]). After
/// values are inlined (none into a test now): one inlined later where it might be
/// skipped would not be read where it was.
/// Lines within a block comment are left as they are.
pub fn logical_tests(text: &str, fields: &PlainFields) -> String {
    let mut out = String::with_capacity(text.len());
    let mut inside = false;
    for l in steps(text.split_inclusive('\n')) {
        let was = inside;
        inside = ends_in_comment(l, inside);
        match logical_line(l, fields).filter(|_| !was) {
            Some(n) => out.push_str(&n),
            None => out.push_str(l),
        }
    }
    out
}

/// Whether line `l` (begun within a block comment when `inside`) ends within one:
/// literals skipped, a line comment ending the line.
fn ends_in_comment(l: &str, inside: bool) -> bool {
    let b = l.as_bytes();
    let mut inside = inside;
    let mut i = 0;
    while let Some(&c) = b.get(i) {
        if inside {
            if c == b'*' && b.get(i + 1) == Some(&b'/') {
                inside = false;
                i += 1;
            }
        } else {
            match c {
                b'"' | b'\'' => loop {
                    i += 1;
                    match b.get(i) {
                        None => return false,
                        Some(b'\\') => i += 1,
                        Some(&x) if x == c => break,
                        _ => {}
                    }
                },
                b'/' if b.get(i + 1) == Some(&b'/') => return false,
                b'/' if b.get(i + 1) == Some(&b'*') => {
                    inside = true;
                    i += 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    inside
}

/// Line `l` with the test of its `if`, `else if` or loop written by [`logical_test`].
fn logical_line(l: &str, fields: &PlainFields) -> Option<String> {
    let pad = indent(l);
    let t = l.trim_end_matches('\n').get(pad..)?;
    let (head, tail) = ["} else if (", "if (", "while (", "} while ("]
        .iter()
        .find_map(|h| {
            let tail = if h.starts_with("} while") {
                ");"
            } else {
                ") {"
            };
            t.starts_with(h).then_some((*h, tail))
        })?;
    let c = t.strip_prefix(head)?.strip_suffix(tail)?;
    if !balanced(c) {
        return None;
    }
    let eol = if l.ends_with('\n') { "\n" } else { "" };
    Some(format!(
        "{}{head}{}{tail}{eol}",
        " ".repeat(pad),
        logical_test(c, fields)?
    ))
}

/// Whether `w` is one Java name (ASCII).
fn is_name(w: &str) -> bool {
    let mut cs = w.chars();
    cs.next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && cs.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        && !JAVA_KEYWORDS.contains(&w)
}

/// Method text `text` (restructure mode) with a boolean chosen by a test written as
/// the test: `L: { .. if (c) { z = false; break L; } z = true; }` as `.. z = !c;` (where
/// nothing else leaves to `L`), `z = e; return z;` as `return e;` (where `z` is a
/// boolean nothing else uses), `x ^ true` as `!x`, a test of a boolean against
/// `true` or `false` as the boolean (see [`bool_test`]) and `if (a) { if (b) { .. } }`
/// (nothing else in either, no `else`) as `if (a && b) { .. }`.
pub fn fold_booleans(text: &str) -> String {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    // Each round folds one, looking on from where the last one did (a fold changes
    // nothing before it but a declaration it takes away); past this many, the rest stay.
    let mut from = 0;
    for _ in steps(0..256) {
        match fold_boolean(&mut lines, from) {
            Some(at) => from = at,
            None => break,
        }
    }
    lines.concat()
}

/// Spaces line `l` starts with.
fn indent(l: &str) -> usize {
    l.len() - l.trim_start_matches(' ').len()
}

/// Name statement `s` declares (`T x;`, `T x = e;`).
fn declared_name(s: &str) -> Option<&str> {
    let head = s.strip_suffix(';')?;
    let head = head.split_once(" = ").map_or(head, |(h, _)| h);
    declares(s).then(|| head.rsplit_once(' ').map(|(_, n)| n))?
}

/// The names line `l` names (as names of the body, not members), each as often as it
/// does.
fn line_names(l: &str) -> Vec<String> {
    identifiers(l)
        .into_iter()
        .filter(|&(_, _, m)| !m)
        .map(|(_, w, _)| w.to_string())
        .collect()
}

/// Whether line `t` (trimmed) is a jump's label (`L0006:`), which a jump may come to
/// from anywhere.
fn label_line(t: &str) -> bool {
    t.strip_suffix(':').is_some_and(is_name)
}

/// Whether expression `e` is a call (or makes an object): one that can stand as a
/// statement.
fn call(e: &str) -> bool {
    e.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && e.ends_with(')')
        && balanced(e)
        && top_operators(e).is_some_and(|o| o.is_empty())
}

/// `text` (restructure mode, a class's) with each variable declared bare (`T x;`)
/// declared where it is first assigned (`T x = e;`) instead, where that assignment is a
/// statement of its own naming `x` first, and `x` is named after it only within its
/// block (a line indented less and closing a block ends that) and declared no more;
/// named nowhere else, a call's value is dropped (`e;`). A line indented less that
/// closes no block (a jump's label, where a method keeps its jumps) or a label between
/// leaves the variable as it is: control may come back.
pub fn declare_at_assign(text: &str) -> String {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    let mut named: Vec<Vec<String>> = lines.iter().map(|l| line_names(l)).collect();
    // Lines taken out (left in place, passed over), each line's indent (none for a
    // blank one or one taken out), the lines naming each name, and the labels.
    let mut gone = vec![false; lines.len()];
    let mut indents = MinTree::new(lines.iter().map(|l| {
        if l.trim().is_empty() {
            usize::MAX
        } else {
            indent(l)
        }
    }));
    let mut occ: HashMap<String, Vec<usize>> = HashMap::new();
    for (k, ns) in named.iter().enumerate() {
        for w in ns {
            let at = occ.entry(w.clone()).or_default();
            if at.last() != Some(&k) {
                at.push(k);
            }
        }
    }
    let labels: Vec<usize> = (0..lines.len())
        .filter(|&k| lines.get(k).is_some_and(|l| label_line(l.trim())))
        .collect();
    for d in 0..lines.len() {
        let seen = Seen {
            lines: &lines,
            gone: &gone,
            indents: &indents,
            occ: &occ,
            labels: &labels,
        };
        let Some((a, new)) = declared_at_assign(&seen, d) else {
            continue;
        };
        // The names line `a` names now, and the line `d` no longer there.
        let new_names = line_names(&new);
        if let Some(old) = named.get(a) {
            for w in old.iter().filter(|w| !new_names.contains(w)) {
                if let Some(at) = occ.get_mut(w)
                    && let Ok(i) = at.binary_search(&a)
                {
                    at.remove(i);
                }
            }
            for w in new_names.iter().filter(|w| !old.contains(w)) {
                let at = occ.entry(w.clone()).or_default();
                if let Err(i) = at.binary_search(&a) {
                    at.insert(i, a);
                }
            }
        }
        if let Some(n) = named.get_mut(a) {
            *n = new_names;
        }
        if let Some(l) = lines.get_mut(a) {
            *l = new;
        }
        if let Some(g) = gone.get_mut(d) {
            *g = true;
        }
        indents.set(d, usize::MAX);
    }
    lines
        .iter()
        .zip(&gone)
        .filter(|(_, g)| !**g)
        .map(|(l, _)| l.as_str())
        .collect()
}

/// Least values over ranges of a list, each changed alone (a segment tree).
struct MinTree {
    /// Leaves from `size` on, each node above the least of its two below.
    nodes: Vec<usize>,
    size: usize,
}

impl MinTree {
    fn new(values: impl ExactSizeIterator<Item = usize>) -> MinTree {
        let size = values.len().next_power_of_two().max(1);
        let mut nodes = vec![usize::MAX; 2 * size];
        for (k, v) in values.enumerate() {
            if let Some(n) = nodes.get_mut(size + k) {
                *n = v;
            }
        }
        let mut t = MinTree { nodes, size };
        for k in (1..size).rev() {
            t.pull(k);
        }
        t
    }

    /// Node `k` made the least of its two below.
    fn pull(&mut self, k: usize) {
        let at = |i: usize| self.nodes.get(i).copied().unwrap_or(usize::MAX);
        let m = at(2 * k).min(at(2 * k + 1));
        if let Some(n) = self.nodes.get_mut(k) {
            *n = m;
        }
    }

    fn set(&mut self, at: usize, v: usize) {
        let mut k = self.size + at;
        if let Some(n) = self.nodes.get_mut(k) {
            *n = v;
        }
        while k > 1 {
            k /= 2;
            self.pull(k);
        }
    }

    /// The least value at `from..to`.
    fn min(&self, from: usize, to: usize) -> usize {
        let at = |i: usize| self.nodes.get(i).copied().unwrap_or(usize::MAX);
        let (mut l, mut r) = (
            self.size + from.min(self.size),
            self.size + to.min(self.size),
        );
        let mut m = usize::MAX;
        while l < r {
            if l % 2 == 1 {
                m = m.min(at(l));
                l += 1;
            }
            if r % 2 == 1 {
                r -= 1;
                m = m.min(at(r));
            }
            l /= 2;
            r /= 2;
        }
        m
    }

    /// The first place from `from` on with a value under `x`.
    fn first_below(&self, from: usize, x: usize) -> Option<usize> {
        let below = |i: usize| self.nodes.get(i).is_some_and(|&v| v < x);
        if from >= self.size {
            return None;
        }
        // Up from `from`'s leaf to the first node holding one, each to the right of
        // those passed; then down to its first one.
        let mut k = self.size + from;
        while !below(k) {
            // Past a right child: up until one is a left child, then its right sibling.
            while k % 2 == 1 {
                k /= 2;
            }
            if k == 0 {
                return None;
            }
            k += 1;
        }
        while k < self.size {
            k = if below(2 * k) { 2 * k } else { 2 * k + 1 };
        }
        Some(k - self.size)
    }
}

/// What [`declared_at_assign`] looks at: the lines (some taken out), their indents, the
/// lines naming each name and the labels.
struct Seen<'a> {
    lines: &'a [String],
    gone: &'a [bool],
    indents: &'a MinTree,
    occ: &'a HashMap<String, Vec<usize>>,
    labels: &'a [usize],
}

/// Method text `text` (restructure mode) of class `own` (as written) with the receiver
/// left implicit where Java takes the same member so: `this.m(..)` as `m(..)` (a method
/// of this class or its superclasses), `own.m(..)` as `m(..)`, and `own.f` as `f` for a
/// static field `f` of the class (in `fields`; not a member class) when no name in the
/// text is spelled `f` otherwise (no variable or parameter hides it). Strings and
/// comments are left alone. `own.m(..)` stays where Java could take an instance method
/// of that name instead: unless `instance` lists the names that may be one (`None`: any).
pub fn implicit_receivers(
    text: &str,
    own: &str,
    fields: &HashSet<String>,
    instance: Option<&HashSet<String>>,
) -> String {
    let ids = identifiers(text);
    // Names the text holds otherwise: anything not after a dot.
    let bare: HashSet<&str> = ids.iter().filter(|e| !e.2).map(|e| e.1).collect();
    let own_parts: Vec<&str> = own.split('.').collect();
    // The class's first word named as anything but a qualifier (a variable `C` of class
    // `C`): its members are left as written.
    let first = own_parts.first().copied().unwrap_or_default();
    let qualifier = ids.iter().all(|e| {
        e.2 || e.1 != first
            || text
                .get(e.0 + e.1.len()..)
                .is_some_and(|r| r.starts_with('.'))
    });
    let mut drop: Vec<(usize, usize)> = Vec::new();
    for (n, &(i, w, member)) in ids.iter().enumerate() {
        if member {
            continue;
        }
        // The receiver's words, each right after the last's dot.
        let parts: &[&str] = if w == "this" {
            &["this"]
        } else if qualifier {
            &own_parts
        } else {
            continue;
        };
        let mut end = i;
        let mut ok = true;
        for (k, part) in parts.iter().enumerate() {
            let Some(&(j, v, _)) = ids.get(n + k) else {
                ok = false;
                break;
            };
            let after_dot = k == 0 || text.get(end..j) == Some(".");
            if v != *part || !after_dot {
                ok = false;
                break;
            }
            end = j + v.len();
        }
        let Some(&(j, name, _)) = ids.get(n + parts.len()) else {
            continue;
        };
        // (`C.class`, `C.this`: neither called nor a static field.)
        if !ok || text.get(end..j) != Some(".") {
            continue;
        }
        let rest = text.get(j + name.len()..).unwrap_or_default();
        let called =
            rest.starts_with('(') && (w == "this" || instance.is_some_and(|s| !s.contains(name)));
        let field = w != "this" && !called && fields.contains(name) && !bare.contains(name);
        if called || field {
            drop.push((i, j));
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut k = 0;
    for (i, j) in drop {
        if let Some(h) = text.get(k..i) {
            out.push_str(h);
        }
        k = j;
    }
    if let Some(t) = text.get(k..) {
        out.push_str(t);
    }
    out
}

/// Method text `text` (restructure mode) with each caught exception's variable named
/// as the reference decompiler names it: `unused` where its handler never names it, else
/// `th` for a `Throwable`, `e` for another; each made unique in the method (`e2`,
/// `unused2`). A variable named by debug information (in `kept`) keeps its name.
pub fn name_catches(text: &str, kept: &HashSet<String>) -> String {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    // The variable of the `catch` on line `k`: its type and name.
    let caught = |l: &str| -> Option<(String, String)> {
        let t = l.trim();
        let head = t.strip_prefix("} catch (")?.strip_suffix(") {")?;
        let (ty, x) = head.rsplit_once(' ')?;
        is_name(x).then(|| (ty.to_string(), x.to_string()))
    };
    let catches: Vec<(usize, String, String)> = lines
        .iter()
        .enumerate()
        .filter_map(|(k, l)| caught(l).map(|(ty, x)| (k, ty, x)))
        .collect();
    let renamed: HashSet<String> = catches
        .iter()
        .map(|c| c.2.clone())
        .filter(|x| !kept.contains(x))
        .collect();
    // Names the method holds otherwise.
    let mut taken: HashSet<String> = identifiers(text)
        .into_iter()
        .filter(|e| !e.2 && !renamed.contains(e.1))
        .map(|e| e.1.to_string())
        .collect();
    let mut tried = HashMap::new();
    for (k, ty, x) in catches {
        if !renamed.contains(&x) {
            continue;
        }
        let Some(pad) = lines.get(k).map(|l| indent(l)) else {
            continue;
        };
        // The handler: the lines after, to the next one indented no deeper.
        let end = (k + 1..lines.len())
            .steps()
            .find(|&j| {
                lines
                    .get(j)
                    .is_some_and(|l| !l.trim().is_empty() && indent(l) <= pad)
            })
            .unwrap_or(lines.len());
        let names = |l: &str| identifiers(l).iter().any(|e| !e.2 && e.1 == x);
        let used = lines
            .get(k + 1..end)
            .unwrap_or_default()
            .iter()
            .any(|l| names(l));
        let base = if !used {
            "unused"
        } else if ty == "java.lang.Throwable" {
            "th"
        } else {
            "e"
        };
        let n = unique_name(base, &mut taken, &mut tried);
        for j in steps(k..end) {
            if let Some(l) = lines.get_mut(j) {
                let mut out = String::with_capacity(l.len());
                let mut at = 0;
                for (i, w, member) in identifiers(l) {
                    if member || w != x || (j == k && !l.get(..i).is_some_and(|h| h.ends_with(' ')))
                    {
                        continue;
                    }
                    if let Some(h) = l.get(at..i) {
                        out.push_str(h);
                    }
                    out.push_str(&n);
                    at = i + w.len();
                }
                if let Some(t) = l.get(at..) {
                    out.push_str(t);
                }
                *l = out;
            }
        }
    }
    lines.concat()
}

/// What a line opening a block opens.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Opened {
    Loop,
    Switch,
    Other,
}

/// What line `t` (trimmed, ending with `{`) opens, and the labels it gives that.
fn opened(t: &str) -> (Opened, Vec<&str>) {
    let (labels, rest) = labeled(t);
    let kind = if rest.starts_with("while (") || rest.starts_with("for (") || rest == "do {" {
        Opened::Loop
    } else if rest.starts_with("switch (") {
        Opened::Switch
    } else {
        Opened::Other
    };
    (kind, labels)
}

/// `text` (restructure mode, a method's) with each statement `x = x op e;` written
/// `x op= e;` (`x++;`, `x--;` for `+ 1`, `- 1`), after the reference decompiler's
/// `PrepareForCodeGen.modifyArith` and `SimplifyVisitor.convertFieldArith`: `x` a
/// variable or a field (`this.f`, `o.f`, `C.f`: names joined by dots), `op` an
/// arithmetic, shift or bit operator, and `e` what `op` takes as its right operand
/// whole (brackets round all of it taken off: Java reads all after `op=` as one).
///
/// The same in Java where the statement compiles: `x op= e` is `x = (T) (x op e)`,
/// the cast nothing where `x op e` is already one `x` takes, and `x`'s receivers read
/// once rather than twice, with nothing run between the two reads. The text has no `+`
/// joining strings (concatenation is written as the calls it is), so `x + 1` adds a
/// number, and `x++` is the same.
///
/// Left where the statement could not be compiled as written, for a variable whose type
/// the text tells (a `byte`, `short` or `char` takes no `int` operation's value; an
/// `int` none of a `long`, `float` or `double`): `x op= e` would compile, narrowing, and
/// hide what is wrong.
pub fn compound_assigns(text: &str) -> String {
    let lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    lines
        .iter()
        .enumerate()
        .map(|(k, line)| compound_assign(&lines, k, line).unwrap_or_else(|| line.clone()))
        .collect()
}

/// Line `line` (line `k` of `lines`) as [`compound_assigns`] writes it, `None` where it
/// is left.
fn compound_assign(lines: &[String], k: usize, line: &str) -> Option<String> {
    let (body, end) = match line.strip_suffix('\n') {
        Some(b) => (b, "\n"),
        None => (line, ""),
    };
    let pad = indent(body);
    let statement = body.get(pad..)?.strip_suffix(';')?;
    let (target, value) = statement.split_once(" = ")?;
    let names = target.strip_prefix("this.").unwrap_or(target);
    if !names.split('.').all(is_name) {
        return None;
    }
    let (op, operand) = value
        .strip_prefix(target)?
        .strip_prefix(' ')?
        .split_once(' ')?;
    if !matches!(
        op,
        "+" | "-" | "*" | "/" | "%" | "<<" | ">>" | ">>>" | "&" | "|" | "^"
    ) {
        return None;
    }
    let strength = binds(op)?;
    // Bound to `op` whole: each operator in it outside brackets binding tighter (an equal
    // one groups leftward, taking `x op` with it), or one bracketed group.
    let group = operand
        .strip_prefix('(')
        .and_then(|o| o.strip_suffix(')'))
        .filter(|inner| balanced_group(inner));
    let operand = match group {
        Some(inner) => inner,
        None if top_operators(operand)?
            .iter()
            .all(|o| binds(o).is_some_and(|b| b > strength)) =>
        {
            operand
        }
        None => return None,
    };
    if operand.is_empty() {
        return None;
    }
    // The type of the operation, where the text tells it: the wider of its operands'
    // (a shift's its left one's), at least an `int`; a boxed number's as its value's.
    let ty = is_name(target)
        .then(|| declared_type(lines, k, target))
        .flatten()
        .map(|t| unboxed(&t).to_string());
    if let Some(ty) = &ty {
        if matches!(ty.as_str(), "byte" | "short" | "char") {
            return None;
        }
        let shift = matches!(op, "<<" | ">>" | ">>>");
        let wide = if shift {
            0
        } else {
            widest_in(lines, k, operand)
        };
        if numeric_rank(ty).is_some_and(|r| r < wide) {
            return None;
        }
    }
    // `++` of a number only (of a variable of another type, a string's, `+= 1`).
    let number = ty.as_deref().is_none_or(|t| numeric_rank(t).is_some());
    let lead = body.get(..pad)?;
    let written = match (op, operand) {
        ("+", "1" | "1L") if number => format!("{target}++"),
        ("-", "1" | "1L") if number => format!("{target}--"),
        _ => format!("{target} {op}= {operand}"),
    };
    Some(format!("{lead}{written};{end}"))
}

/// How wide numeric type `t` is (`int` and narrower 0, `long` 1, `float` 2, `double`
/// 3), `None` for no such type.
fn numeric_rank(t: &str) -> Option<usize> {
    match t {
        "byte" | "short" | "char" | "int" => Some(0),
        "long" => Some(1),
        "float" => Some(2),
        "double" => Some(3),
        _ => None,
    }
}

/// The primitive type a boxed number's class (`Integer`, `java.lang.Long`) holds, any
/// other type as it is.
fn unboxed(t: &str) -> &str {
    match t.strip_prefix("java.lang.").unwrap_or(t) {
        "Integer" => "int",
        "Long" => "long",
        "Short" => "short",
        "Byte" => "byte",
        "Character" => "char",
        "Float" => "float",
        "Double" => "double",
        "Boolean" => "boolean",
        _ => t,
    }
}

/// The widest numeric type ([`numeric_rank`]) expression `e` (in line `k` of `lines`)
/// names that the text tells: of its number literals, its primitive casts and its
/// variables declared in the method; 0 where none. Wider than its type may be (a cast
/// narrows what it is of, a call takes its own arguments), never narrower but for what
/// the text does not tell (fields, calls, elements).
fn widest_in(lines: &[String], k: usize, e: &str) -> usize {
    let Some(bare) = without_literals(e) else {
        return 0;
    };
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$' || c == '.';
    let chars: Vec<char> = bare.chars().collect();
    let mut widest = 0;
    let mut at = 0;
    while at < chars.len() {
        if !chars.get(at).is_some_and(|&c| word(c)) {
            at += 1;
            continue;
        }
        let start = at;
        while chars.get(at).is_some_and(|&c| word(c)) {
            at += 1;
            // A number's exponent's sign (`1e-10f`) within it.
            let digits = chars.get(start).is_some_and(|c| c.is_ascii_digit());
            let hex = chars.get(start + 1).is_some_and(|c| *c == 'x' || *c == 'X');
            if digits
                && !hex
                && chars.get(at - 1).is_some_and(|c| *c == 'e' || *c == 'E')
                && chars.get(at).is_some_and(|c| *c == '-' || *c == '+')
            {
                at += 1;
            }
        }
        let token: String = chars.get(start..at).unwrap_or_default().iter().collect();
        let before = start.checked_sub(1).and_then(|b| chars.get(b)).copied();
        let next = chars
            .get(at..)
            .unwrap_or_default()
            .iter()
            .find(|c| **c != ' ');
        let rank = if token.starts_with(|c: char| c.is_ascii_digit()) {
            known_type(&token).and_then(numeric_rank)
        } else if before == Some('(') && next == Some(&')') && numeric_rank(&token).is_some() {
            // What it casts is of its type: passed over.
            at = past_operand(&chars, at);
            numeric_rank(&token)
        } else if is_name(&token) && before != Some('.') && next != Some(&'(') {
            // An element's type, where it is read from an array.
            let element = next == Some(&'[');
            declared_type(lines, k, &token).and_then(|t| {
                let t = if element {
                    t.trim_end_matches("[]")
                } else {
                    &t
                };
                numeric_rank(unboxed(t))
            })
        } else {
            None
        };
        widest = widest.max(rank.unwrap_or(0));
    }
    widest
}

/// In `chars`, where a cast's operand ends, from `at`, the cast's closing bracket: past a
/// bracketed group, or a word with the elements, calls and members after it.
fn past_operand(chars: &[char], at: usize) -> usize {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$' || c == '.';
    let mut j = at + 1;
    while chars.get(j) == Some(&' ') {
        j += 1;
    }
    let group = |j: usize| -> usize {
        let mut depth = 0i32;
        for (n, c) in chars.iter().enumerate().skip(j) {
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return n + 1;
                    }
                }
                _ => {}
            }
        }
        chars.len()
    };
    if chars.get(j) == Some(&'(') {
        return group(j);
    }
    while chars.get(j).is_some_and(|&c| word(c)) {
        j += 1;
    }
    while matches!(chars.get(j), Some('[' | '(')) {
        j = group(j);
        while chars.get(j).is_some_and(|&c| word(c)) {
            j += 1;
        }
    }
    j
}

/// Whether `e` is whole in itself: no bracket in it closes one it did not open (so
/// `a) + (b` is not, though its brackets pair).
fn balanced_group(e: &str) -> bool {
    let Some(bare) = without_literals(e) else {
        return false;
    };
    let mut depth = 0i32;
    for c in bare.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

/// `text` (restructure mode, a method's) with each loop `while (c) { ..; u; }` that a
/// declaration `T i = e;` comes right before (only comments between) written
/// `for (T i = e; c; u) { .. }`, after the reference decompiler's
/// `LoopRegionVisitor.checkForIndexedLoop`: `c` names `i`; `u`, the body's last statement,
/// steps `i` (`i++`, `i--`, `i += v`, `i -= v`: `v` a number, or a name the body does not
/// declare, as `u` is read outside it) and nothing else in the body changes it; nothing
/// after the loop, in the block declaring `i`, names it (its scope ends with the loop);
/// and no `continue` in the body goes on with this loop (in a `for` it runs `u` first, in
/// a `while` it does not). The line comments right before `u` go before the `for`, with
/// it.
pub fn for_loops(text: &str) -> String {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    // From the last loop up: what is changed (the loop's lines, its declaration's) is at
    // or after the declaration, so the places of the loops before stay.
    for w in steps((0..lines.len()).rev()) {
        let Some((decl, notes, step, head)) = for_loop(&lines, w) else {
            continue;
        };
        if !(decl < w && w < notes && notes <= step && step < lines.len()) {
            continue;
        }
        // The comments before the step, a level out, and the step: taken out.
        let mut moved: Vec<String> = lines
            .drain(notes..=step)
            .map(|l| {
                l.strip_prefix("    ")
                    .map_or_else(|| l.clone(), str::to_string)
            })
            .collect();
        moved.pop();
        if let Some(h) = lines.get_mut(w) {
            *h = head;
        }
        lines.remove(decl);
        // Before the header (now at `w - 1`).
        let at = (w - 1).min(lines.len());
        lines.splice(at..at, moved);
    }
    lines.concat()
}

/// For the loop whose header is line `w` of `lines`, as [`for_loops`] writes it: the line
/// of its declaration, the first of the line comments right before its last statement (that
/// statement's own where none), that statement's, and its header written as a `for`.
fn for_loop(lines: &[String], w: usize) -> Option<(usize, usize, usize, String)> {
    let line = lines.get(w)?;
    let pad = indent(line);
    let (labels, rest) = labeled(line.trim());
    let cond = rest.strip_prefix("while (")?.strip_suffix(") {")?;
    if cond == "true" || !balanced_group(cond) {
        return None;
    }
    let comment = |l: &str| l.trim().is_empty() || l.trim().starts_with("//");
    // The declaration: the statement before, at the loop's indent.
    let decl = (0..w)
        .rev()
        .find(|&d| lines.get(d).is_some_and(|l| !comment(l)))?;
    let d = lines.get(decl)?;
    let s = d.trim();
    let name = declared_name(s)?;
    let (head, init) = s.strip_suffix(';')?.split_once(" = ")?;
    let ty = head.strip_suffix(name)?.strip_suffix(' ')?;
    let tested = line_names(cond).iter().any(|n| n == name);
    if indent(d) != pad || ty.starts_with("final ") || !tested {
        return None;
    }
    // The loop's end: the first line after its header indented no further, its `}`.
    let end = (w + 1..lines.len()).find(|&e| {
        lines
            .get(e)
            .is_some_and(|l| !l.trim().is_empty() && indent(l) <= pad)
    })?;
    let close = lines.get(end)?;
    if indent(close) != pad || close.trim() != "}" {
        return None;
    }
    let body = lines.get(w + 1..end)?;
    // Its last statement, at the body's own indent.
    let at = (0..body.len())
        .rev()
        .find(|&q| body.get(q).is_some_and(|l| !comment(l)))?;
    let last = body.get(at)?;
    let update = last.trim().strip_suffix(';')?;
    if indent(last) != pad + 4 || !steps_name(update, name, body) {
        return None;
    }
    for (r, l) in body.iter().enumerate() {
        if r == at || comment(l) {
            continue;
        }
        if changes(l.trim(), name) || !continues_inner(body, r, &labels) {
            return None;
        }
    }
    // Nothing after the loop names `i`, to the end of the block declaring it.
    if named_in_block(lines.get(end + 1..)?, name)? {
        return None;
    }
    // The step's line comments, right before it (where a variable's scope ends, it
    // stays in the body: `// end local`).
    let notes = (0..at)
        .rev()
        .take_while(|&q| {
            body.get(q)
                .is_some_and(|l| indent(l) == pad + 4 && l.trim().starts_with("// line "))
        })
        .last()
        .unwrap_or(at);
    let eol = if line.ends_with('\n') { "\n" } else { "" };
    let labels: String = labels.iter().map(|l| format!("{l}: ")).collect();
    let head = format!(
        "{}{labels}for ({ty} {name} = {init}; {cond}; {update}) {{{eol}",
        " ".repeat(pad)
    );
    Some((decl, w + 1 + notes, w + 1 + at, head))
}

/// Whether `lines` (the ones after a statement) name variable `name` before the end of
/// the block they are in: the first `}` closing a block not opened in them (a case's
/// label ends no block; a braced case after it opens and closes its own). Each brace
/// counted, outside literals and comments; the line closing it read up to its `}` (what
/// is before it is in the block). None where a line's literal or block comment is not
/// closed in it (not read).
fn named_in_block(lines: &[String], name: &str) -> Option<bool> {
    let mut depth = 0usize;
    for l in steps(lines) {
        let code = code_of(l)?;
        let mut closed = None;
        for (k, c) in code.char_indices() {
            match c {
                '{' => depth += 1,
                '}' => match depth.checked_sub(1) {
                    Some(d) => depth = d,
                    None => {
                        closed = Some(k);
                        break;
                    }
                },
                _ => {}
            }
        }
        let read = code.get(..closed.unwrap_or(code.len())).unwrap_or_default();
        if line_names(read).iter().any(|n| n == name) {
            return Some(true);
        }
        if closed.is_some() {
            break;
        }
    }
    Some(false)
}

/// `text` (restructure mode, a method's, its `for` headers as [`for_loops`] writes them)
/// with each loop over an array's indexes that reads only its elements, in order, written
/// as a `for` over the array, as the reference decompiler's `checkArrayForEach` writes
/// one: `for (int i = 0; i < n; i++) { T x = a[i]; ..}` (`n` the array's `a.length`, the
/// statement declaring it right before the loop, or `a.length` itself) becomes
/// `for (T x : a) { ..}`. Where `i` is named nowhere else in the body and `a` (a variable)
/// is changed nowhere in it; the element read first of the body's statements (as the
/// loop reads it, each time round), nothing in it changing `n`. `n`'s declaration goes
/// with it where nothing names `n` in the body or after it in its block.
///
/// Then, each loop over an array that its declaration `T[] a = e;` comes right before
/// (only comments between) is written over `e` (read once there, as before the loop),
/// where nothing else names `a` in the body or after it in its block and `e` is not
/// `null` (a `for` over it is not Java). After every loop is written so: an outer loop
/// is then over the array of the arrays its inner ones go over, as written.
pub fn array_for_each(text: &str) -> String {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    // From the last loop up: what changes is at or after the loop's length, so the places
    // of the loops before stay.
    for w in steps((0..lines.len()).rev()) {
        let Some((head, read, length)) = array_loop(&lines, w) else {
            continue;
        };
        if !(read > w && read < lines.len() && length.is_none_or(|d| d < w)) {
            continue;
        }
        lines.remove(read);
        if let Some(h) = lines.get_mut(w) {
            *h = head;
        }
        if let Some(d) = length {
            lines.remove(d);
        }
    }
    for w in steps((0..lines.len()).rev()) {
        let Some((head, declared)) = array_value(&lines, w) else {
            continue;
        };
        if declared >= w {
            continue;
        }
        if let Some(h) = lines.get_mut(w) {
            *h = head;
        }
        lines.remove(declared);
    }
    lines.concat()
}

/// For the loop whose header is line `w` of `lines`, as [`array_for_each`] writes it: its
/// header written over the array, the line reading its element, and the line declaring
/// its length where that goes too.
fn array_loop(lines: &[String], w: usize) -> Option<(String, usize, Option<usize>)> {
    let line = lines.get(w)?;
    let pad = indent(line);
    // No comment or literal on the lines changed (their code is as written).
    let bare = |l: &str| code_of(l).is_some_and(|c| c.trim() == l.trim());
    if !bare(line) {
        return None;
    }
    let (labels, rest) = labeled(line.trim());
    let inner = rest.strip_prefix("for (int ")?.strip_suffix(") {")?;
    let (index, rest) = inner.split_once(" = 0; ")?;
    let bound = rest
        .strip_prefix(index)?
        .strip_prefix(" < ")?
        .strip_suffix(&format!("; {index}++"))?;
    if !is_name(index) {
        return None;
    }
    let comment = |l: &str| l.trim().is_empty() || l.trim().starts_with("//");
    // The loop's end: the first line after its header indented no further, its `}`.
    let end = (w + 1..lines.len()).find(|&e| {
        lines
            .get(e)
            .is_some_and(|l| !l.trim().is_empty() && indent(l) <= pad)
    })?;
    let close = lines.get(end)?;
    if indent(close) != pad || close.trim() != "}" {
        return None;
    }
    let body = lines.get(w + 1..end)?;
    // The first statement: the element read, at the body's indent.
    let first = (0..body.len()).find(|&q| body.get(q).is_some_and(|l| !comment(l)))?;
    let f = body.get(first)?;
    let ft = f.trim();
    let element = declared_name(ft)?;
    let (decl, init) = ft.strip_suffix(';')?.split_once(" = ")?;
    let ty = decl.strip_suffix(element)?.strip_suffix(' ')?;
    let array = init.strip_suffix(&format!("[{index}]"))?;
    if indent(f) != pad + 4 || !bare(f) || !is_name(array) || array == "this" {
        return None;
    }
    // The length: `a.length`, or a variable the statement right before declares so.
    let length = if bound == format!("{array}.length") {
        None
    } else {
        let d = (0..w)
            .rev()
            .find(|&d| lines.get(d).is_some_and(|l| !comment(l)))?;
        let dl = lines.get(d)?;
        let want = format!("int {bound} = {array}.length;");
        if !is_name(bound) || indent(dl) != pad || dl.trim() != want || !bare(dl) {
            return None;
        }
        Some((d, bound))
    };
    let names = [index, array, element];
    if length.is_some_and(|(_, n)| names.contains(&n)) || index == array || index == element {
        return None;
    }
    // `i` named nowhere else in the body, `a` and `n` changed nowhere in it.
    let bound_changed = |t: &str| length.is_some_and(|(_, n)| changes(t, n));
    for (r, l) in body.iter().enumerate() {
        if r == first {
            continue;
        }
        let code = code_of(l)?;
        let t = l.trim();
        if line_names(&code).iter().any(|n| n == index) || changes(t, array) || bound_changed(t) {
            return None;
        }
    }
    // A name the body (but its element read) or the rest of the block names.
    let after = lines.get(end + 1..)?;
    let named = |n: &str| -> Option<bool> {
        let inside = body.iter().enumerate().any(|(r, l)| {
            r != first && code_of(l).is_none_or(|c| line_names(&c).iter().any(|x| x == n))
        });
        Some(inside || named_in_block(after, n)?)
    };
    // The length's declaration goes where nothing else names it.
    let length = match length {
        Some((d, n)) if !named(n)? => Some(d),
        _ => None,
    };
    let eol = if line.ends_with('\n') { "\n" } else { "" };
    let labels: String = labels.iter().map(|l| format!("{l}: ")).collect();
    let head = format!(
        "{}{labels}for ({ty} {element} : {array}) {{{eol}",
        " ".repeat(pad)
    );
    Some((head, w + 1 + first, length))
}

/// For the `for` over an array whose header is line `w` of `lines`, as [`array_for_each`]
/// writes it over the array's value: its header so, and the line declaring the array.
fn array_value(lines: &[String], w: usize) -> Option<(String, usize)> {
    let line = lines.get(w)?;
    let pad = indent(line);
    if code_of(line).is_none_or(|c| c.trim() != line.trim()) {
        return None;
    }
    let (labels, rest) = labeled(line.trim());
    let inner = rest.strip_prefix("for (")?.strip_suffix(") {")?;
    let (element, array) = inner.rsplit_once(" : ")?;
    if !is_name(array) || array == "this" || element.contains(';') {
        return None;
    }
    let comment = |l: &str| l.trim().is_empty() || l.trim().starts_with("//");
    let end = (w + 1..lines.len()).find(|&e| {
        lines
            .get(e)
            .is_some_and(|l| !l.trim().is_empty() && indent(l) <= pad)
    })?;
    let close = lines.get(end)?;
    if indent(close) != pad || close.trim() != "}" {
        return None;
    }
    let body = lines.get(w + 1..end)?;
    let inside = body
        .iter()
        .any(|l| code_of(l).is_none_or(|c| line_names(&c).iter().any(|x| x == array)));
    if inside || named_in_block(lines.get(end + 1..)?, array)? {
        return None;
    }
    let d = (0..w)
        .rev()
        .find(|&d| lines.get(d).is_some_and(|l| !comment(l)))?;
    let dl = lines.get(d)?;
    let commented = ["//", "/*"].iter().any(|c| masked_literals(dl).contains(c));
    if indent(dl) != pad || code_of(dl).is_none() || commented {
        return None;
    }
    let dt = dl.trim();
    let (head, value) = dt.strip_suffix(';')?.split_once(" = ")?;
    let ty = head.strip_suffix(array)?.trim_end();
    if declared_name(dt) != Some(array) || !ty.ends_with(']') || value == "null" {
        return None;
    }
    let eol = if line.ends_with('\n') { "\n" } else { "" };
    let labels: String = labels.iter().map(|l| format!("{l}: ")).collect();
    let head = format!(
        "{}{labels}for ({element} : {value}) {{{eol}",
        " ".repeat(pad)
    );
    Some((head, d))
}

/// `text` (restructure mode, a method's) with each loop over an iterator that reads its
/// next element first and names it nowhere else written as a `for` over what gave it, as
/// the reference decompiler's `checkIterableForEach` writes one:
/// `Iterator it = e.iterator(); while (it.hasNext()) { T x = it.next(); ..}` becomes
/// `for (Object x : e) { ..}` (names written whole or not, as at this stage they are
/// whole), `e` the call's receiver, all of what comes before it. Where the declaration
/// is the statement right before the loop (only comments and declarations of a literal
/// between, of names `e` does not name) and nothing after the loop in its block names
/// `it`. For a method whose `iterator()` calls are each on an `Iterable` (the caller
/// knows), so that `e` is one.
pub fn iterable_for_each(text: &str) -> String {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    // From the last loop up: what changes is at or after the loop's declaration.
    for w in steps((0..lines.len()).rev()) {
        let Some((head, read, decl)) = iterator_loop(&lines, w) else {
            continue;
        };
        if !(decl < w && w < read && read < lines.len()) {
            continue;
        }
        lines.remove(read);
        if let Some(h) = lines.get_mut(w) {
            *h = head;
        }
        lines.remove(decl);
    }
    lines.concat()
}

/// For the loop whose header is line `w` of `lines`, as [`iterable_for_each`] writes it:
/// its header written over the iterable, the line reading its element, and the line
/// declaring the iterator.
fn iterator_loop(lines: &[String], w: usize) -> Option<(String, usize, usize)> {
    let line = lines.get(w)?;
    let pad = indent(line);
    // No comment on the lines changed; no literal either, but in the iterable.
    let bare = |l: &str| code_of(l).is_some_and(|c| c.trim() == l.trim());
    if !bare(line) {
        return None;
    }
    let (labels, rest) = labeled(line.trim());
    let it = rest
        .strip_prefix("while (")?
        .strip_suffix(".hasNext()) {")?;
    if !is_name(it) {
        return None;
    }
    let comment = |l: &str| l.trim().is_empty() || l.trim().starts_with("//");
    // The iterator's declaration, right before: but for comments and declarations of a
    // literal at the loop's indent (`boolean z = false;`, which have no effect the
    // iterator's call could see, before or after it; they stay where they are).
    let of_literal = |l: &str| {
        let t = l.trim();
        indent(l) == pad
            && declared_name(t).is_some()
            && t.strip_suffix(';')
                .and_then(|t| t.split_once(" = "))
                .is_some_and(|(_, v)| literal(v))
    };
    let decl = (0..w)
        .rev()
        .find(|&d| lines.get(d).is_some_and(|l| !comment(l) && !of_literal(l)))?;
    let dl = lines.get(decl)?;
    let dt = dl.trim();
    let commented = ["//", "/*"].iter().any(|c| masked_literals(dl).contains(c));
    if indent(dl) != pad || code_of(dl).is_none() || commented || declared_name(dt) != Some(it) {
        return None;
    }
    let (ty, value) = dt.strip_suffix(';')?.split_once(" = ")?;
    let ty = ty.strip_suffix(it)?.strip_suffix(' ')?;
    let ty = ty.strip_prefix("java.util.").unwrap_or(ty);
    if ty != "Iterator" && !ty.starts_with("Iterator<") {
        return None;
    }
    let iterable = value.strip_suffix(".iterator()")?;
    if iterable.is_empty() || iterable == "super" || !balanced_group(iterable) {
        return None;
    }
    // The call's receiver, all of what comes before it: one postfix expression (no
    // operator outside its brackets, none before it: not `(T) a`, `c ? a : b`, `x = a`;
    // a group in brackets first only where a member or an element of it is taken,
    // `((Map) m).keySet()`), or one in brackets (which are left out).
    let iterable = match iterable
        .strip_prefix('(')
        .and_then(|i| i.strip_suffix(')'))
        .filter(|i| balanced_group(i))
    {
        Some(inner) => inner,
        None => {
            let prefixed = iterable.starts_with(['!', '-', '~', '+'])
                || (iterable.starts_with('(') && !group_taken_from(iterable));
            if prefixed || top_operators(iterable).is_none_or(|o| !o.is_empty()) {
                return None;
            }
            iterable
        }
    };
    // The declarations of a literal between: none of a name `e` names (`p` in
    // `p.Foo.items`, read as the variable once declared before the loop).
    let named = line_names(&code_of(iterable)?);
    let between = lines.get(decl + 1..w)?;
    if between
        .iter()
        .filter_map(|l| declared_name(l.trim()))
        .any(|n| named.iter().any(|x| x == n))
    {
        return None;
    }
    // The loop's end: the first line after its header indented no further, its `}`.
    let end = (w + 1..lines.len()).find(|&e| {
        lines
            .get(e)
            .is_some_and(|l| !l.trim().is_empty() && indent(l) <= pad)
    })?;
    let close = lines.get(end)?;
    if indent(close) != pad || close.trim() != "}" {
        return None;
    }
    let body = lines.get(w + 1..end)?;
    // The first statement: the element read.
    let first = (0..body.len()).find(|&q| body.get(q).is_some_and(|l| !comment(l)))?;
    let f = body.get(first)?;
    let ft = f.trim();
    let element = declared_name(ft)?;
    let (head, init) = ft.strip_suffix(';')?.split_once(" = ")?;
    let et = head.strip_suffix(element)?.strip_suffix(' ')?;
    // `Object` only: the iterable may be of a raw type, whatever the iterator's is.
    let object = et == "Object" || et == "java.lang.Object";
    if indent(f) != pad + 4 || !bare(f) || init != format!("{it}.next()") || !object {
        return None;
    }
    if element == it {
        return None;
    }
    // The element kept in a variable of the code around the loop (`y = (T) x;` next,
    // `y` not declared there) read past the loop: the loop stays (as the reference keeps
    // one whose element is used past it).
    let copy = body
        .get(first + 1..)?
        .iter()
        .find(|l| !comment(l))
        .and_then(|l| l.trim().strip_suffix(';')?.split_once(" = "))
        .and_then(|(y, v)| {
            let v = match v.strip_prefix('(').and_then(|r| r.split_once(") ")) {
                Some((t, rest)) if is_type_name(t) => rest,
                _ => v,
            };
            (is_name(y) && v == element).then_some(y)
        });
    if let Some(y) = copy
        && named_in_block(lines.get(end + 1..)?, y) != Some(false)
    {
        return None;
    }
    // `it` named nowhere else: in the body, or after the loop in its block.
    for (r, l) in body.iter().enumerate() {
        if r != first && code_of(l).is_none_or(|c| line_names(&c).iter().any(|n| n == it)) {
            return None;
        }
    }
    if named_in_block(lines.get(end + 1..)?, it)? {
        return None;
    }
    let eol = if line.ends_with('\n') { "\n" } else { "" };
    let labels: String = labels.iter().map(|l| format!("{l}: ")).collect();
    let head = format!(
        "{}{labels}for ({et} {element} : {iterable}) {{{eol}",
        " ".repeat(pad)
    );
    Some((head, w + 1 + first, decl))
}

/// Whether expression `e`, which starts with a bracket, goes on after the group it opens
/// with `.` or `[` (a member or an element of what is in it: `((Map) m).keySet()`), not
/// with what a cast `(T) a` casts. (Its brackets read outside literals.)
fn group_taken_from(e: &str) -> bool {
    let m = masked_literals(e);
    let mut depth = 0usize;
    for (k, c) in m.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return m.get(k + 1..).is_some_and(|r| r.starts_with(['.', '[']));
                }
            }
            _ => {}
        }
    }
    false
}

/// `text` (restructure mode, a method's, its loops as [`iterable_for_each`] writes them)
/// with each `for (Object x : a) { T y = (T) x; ..}` written `for (T y : a) { ..}`, as the
/// reference decompiler writes a loop over a collection of `T`: where `a` is a parameter
/// whose declared type is one of the standard collections of one type argument (its
/// name written whole, as at this stage names are), `T` (or
/// `? extends T`), and nothing else in the body names `x`. (Its elements are cast to `T`
/// so all the same.)
pub fn typed_for_each(text: &str) -> String {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    // The method's parameters, from its header (the first line opening a block).
    let Some(h) = lines.iter().position(|l| l.trim_end().ends_with('{')) else {
        return text.to_string();
    };
    let head: String = lines.get(..=h).unwrap_or_default().concat();
    let Some((names, types, _)) = named_params(&head) else {
        return text.to_string();
    };
    for w in steps((0..lines.len()).rev()) {
        let Some((header, cast)) = typed_loop(&lines, w, &names, &types) else {
            continue;
        };
        if cast <= w || cast >= lines.len() {
            continue;
        }
        lines.remove(cast);
        if let Some(l) = lines.get_mut(w) {
            *l = header;
        }
    }
    lines.concat()
}

/// For the loop whose header is line `w` of `lines`, as [`typed_for_each`] writes it: its
/// header over the cast elements, and the line casting them.
fn typed_loop(
    lines: &[String],
    w: usize,
    names: &[String],
    types: &[String],
) -> Option<(String, usize)> {
    // Of `java.util` (`Iterable` is of `java.lang`).
    const COLLECTIONS: &[&str] = &[
        "Collection",
        "List",
        "Set",
        "SortedSet",
        "NavigableSet",
        "Queue",
        "Deque",
        "ArrayList",
        "LinkedList",
        "HashSet",
        "LinkedHashSet",
        "TreeSet",
        "ArrayDeque",
        "PriorityQueue",
        "Vector",
        "Stack",
    ];
    let line = lines.get(w)?;
    let pad = indent(line);
    let bare = |l: &str| code_of(l).is_some_and(|c| c.trim() == l.trim());
    if !bare(line) {
        return None;
    }
    let (labels, rest) = labeled(line.trim());
    let (element, over) = rest
        .strip_prefix("for (")?
        .strip_suffix(") {")?
        .split_once(" : ")?;
    let x = element
        .strip_prefix("java.lang.Object ")
        .or_else(|| element.strip_prefix("Object "))?;
    if !is_name(x) {
        return None;
    }
    // The parameter's element type.
    let at = names.iter().position(|n| n == over)?;
    let ty = types.get(at)?;
    let (base, arg) = ty.strip_suffix('>')?.split_once('<')?;
    let known = base == "java.lang.Iterable"
        || base
            .strip_prefix("java.util.")
            .is_some_and(|b| COLLECTIONS.contains(&b));
    let arg = arg.strip_prefix("? extends ").unwrap_or(arg);
    if !known || arg.contains(['<', ',', '?']) {
        return None;
    }
    let comment = |l: &str| l.trim().is_empty() || l.trim().starts_with("//");
    let end = (w + 1..lines.len()).find(|&e| {
        lines
            .get(e)
            .is_some_and(|l| !l.trim().is_empty() && indent(l) <= pad)
    })?;
    let close = lines.get(end)?;
    if indent(close) != pad || close.trim() != "}" {
        return None;
    }
    let body = lines.get(w + 1..end)?;
    // The first statement: `T y = (T) x;`.
    let first = (0..body.len()).find(|&q| body.get(q).is_some_and(|l| !comment(l)))?;
    let f = body.get(first)?;
    let ft = f.trim();
    let y = declared_name(ft)?;
    let (decl, init) = ft.strip_suffix(';')?.split_once(" = ")?;
    let yt = decl.strip_suffix(y)?.strip_suffix(' ')?;
    if indent(f) != pad + 4 || !bare(f) || yt != arg || init != format!("({arg}) {x}") || y == x {
        return None;
    }
    // `x` named nowhere else in the body.
    for (r, l) in body.iter().enumerate() {
        if r != first && code_of(l).is_none_or(|c| line_names(&c).iter().any(|n| n == x)) {
            return None;
        }
    }
    let eol = if line.ends_with('\n') { "\n" } else { "" };
    let labels: String = labels.iter().map(|l| format!("{l}: ")).collect();
    let header = format!(
        "{}{labels}for ({arg} {y} : {over}) {{{eol}",
        " ".repeat(pad)
    );
    Some((header, w + 1 + first))
}

/// `text` (restructure mode, a method's) with each `break L;` in a `switch` (no loop or
/// other `switch` between) whose label's block ends right after that `switch` (only the
/// ends of labeled blocks between) written `break;`: Java leaves the `switch` so, to the
/// same place. After the reference decompiler's `SwitchRegionMaker.insertBreaks` (each
/// way out of a case a `break`). A labeled block no jump names any more is then written
/// without its label, its lines a level out, where what it declares is named nowhere
/// after it.
///
/// First, the statements after a `switch` with no `default` to the end of the labeled
/// block it is right in, where no case goes on to them (each way out of the `switch` a
/// jump past them: its last case ends in one, no `break;` leaves it), are written as its
/// `default` (they run where no case is taken, and only then), as the reference
/// decompiler writes a `switch` whose default goes on after it. (Blocks indented 4 spaces
/// a level, as the writer writes them.)
pub fn switch_breaks(text: &str) -> String {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    // One `switch` a round: the places of the others move.
    for _ in steps(0..256) {
        let Some(spans) = Spans::of(&lines) else {
            return text.to_string();
        };
        let Some((s, c, e, broken)) = spans.defaulted(&lines) else {
            break;
        };
        let pad = " ".repeat(indent(lines.get(s).map_or("", |l| l.as_str())) + 4);
        let post: Vec<String> = lines.get(c + 1..e).unwrap_or_default().to_vec();
        let mut written = vec![format!("{pad}default: {{\n")];
        for l in &post {
            written.push(if l.trim().is_empty() {
                l.clone()
            } else {
                format!("        {l}")
            });
        }
        // (The last case: a `break` ending it changes nothing, so only where it is surely
        // reached, as the reference decompiler writes one.)
        if broken {
            written.push(format!("{pad}    break;\n"));
        }
        written.push(format!("{pad}}}\n"));
        let tail: Vec<String> = lines.drain(c..e).collect();
        let close = tail.into_iter().next().unwrap_or_default();
        written.push(close);
        lines.splice(c..c, written);
    }
    let Some(spans) = Spans::of(&lines) else {
        return text.to_string();
    };
    for k in steps(0..lines.len()) {
        let Some(line) = lines.get(k) else {
            continue;
        };
        let Some((lead, label)) = labeled_break(line) else {
            continue;
        };
        if spans.leaves_switch_to(&lines, k, label) {
            let eol = if line.ends_with('\n') { "\n" } else { "" };
            let written = format!("{lead}break;{eol}");
            if let Some(l) = lines.get_mut(k) {
                *l = written;
            }
        }
    }
    // A case's `if (c) { ..; break; } ..; break;`: `if (c) { .. } else { .. } break;`, one
    // a round.
    for _ in steps(0..256) {
        let Some(spans) = Spans::of(&lines) else {
            break;
        };
        let Some((i, then_end, end)) = spans.common_break(&lines) else {
            break;
        };
        let pad = " ".repeat(indent(lines.get(i).map_or("", |l| l.as_str())));
        let has_code = |l: &String| code_of(l).is_none_or(|c| !c.trim().is_empty());
        // Nothing but the `break` in the `if`: it is written negated, around what follows
        // (as the reference decompiler turns an `if` with nothing in its own branch).
        let only = lines
            .get(i + 1..then_end)
            .is_some_and(|b| b.iter().filter(|l| has_code(l)).count() == 1);
        // The test as written (its literals as they are: no comment is on its line).
        let test = lines.get(i).and_then(|l| {
            Some(
                l.trim()
                    .strip_prefix("if (")?
                    .strip_suffix(") {")?
                    .to_string(),
            )
        });
        let test = match test {
            Some(t) => t,
            None if only => break,
            None => String::new(),
        };
        let rest: Vec<String> = lines.drain(then_end + 1..end).collect();
        if only {
            let head = format!("{pad}if ({}) {{\n", negated(&test));
            // The `if`'s comments, before it.
            let mut written: Vec<String> = lines
                .get(i + 1..then_end)
                .unwrap_or_default()
                .iter()
                .filter(|l| !has_code(l))
                .map(|l| {
                    l.strip_prefix("    ")
                        .map_or_else(|| l.clone(), str::to_string)
                })
                .collect();
            written.push(head);
            written.extend(rest.iter().map(|l| {
                if l.trim().is_empty() {
                    l.clone()
                } else {
                    format!("    {l}")
                }
            }));
            written.push(format!("{pad}}}\n"));
            lines.splice(i..=then_end, written);
            continue;
        }
        let code = rest
            .iter()
            .any(|l| code_of(l).is_none_or(|c| !c.trim().is_empty()));
        let mut written = Vec::new();
        if code {
            if let Some(l) = lines.get_mut(then_end) {
                *l = format!("{pad}}} else {{\n");
            }
            written.extend(rest.iter().map(|l| {
                if l.trim().is_empty() {
                    l.clone()
                } else {
                    format!("    {l}")
                }
            }));
            written.push(format!("{pad}}}\n"));
        } else {
            written = rest;
        }
        lines.splice(then_end + 1..then_end + 1, written);
        // The `break` ending the `if`'s own statements, last before its end.
        let last = (i + 1..then_end).rev().find(|&k| {
            lines
                .get(k)
                .is_some_and(|l| code_of(l).is_none_or(|c| !c.trim().is_empty()))
        });
        if let Some(k) = last {
            lines.remove(k);
        }
    }
    // One block a round: the places of the others move.
    for _ in steps(0..256) {
        let Some(spans) = Spans::of(&lines) else {
            break;
        };
        let Some((open, close)) = spans.unnamed_block(&lines) else {
            break;
        };
        for l in lines.get_mut(open + 1..close).unwrap_or_default() {
            if let Some(r) = l.strip_prefix("    ") {
                *l = r.to_string();
            }
        }
        lines.remove(close);
        lines.remove(open);
    }
    lines.concat()
}

/// Whether statement `t` (a line, trimmed) is a jump: `return`, `throw`, `continue`, or a
/// `break` to a label.
fn ends_in_jump(t: &str) -> bool {
    [
        "return;",
        "return ",
        "throw ",
        "continue;",
        "continue ",
        "break ",
    ]
    .iter()
    .any(|j| t.starts_with(j))
}

/// Whether code `t` (a line's, see [`code_of`]) has a `break` to no label (`break;`, or
/// `break` ending the line: its `;` on another).
fn bare_break(t: &str) -> bool {
    t.match_indices("break").any(|(at, _)| {
        let before = t.get(..at).and_then(|b| b.chars().next_back());
        let after = t.get(at + "break".len()..).unwrap_or_default();
        !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
            && (after.trim_start().starts_with(';') || after.trim().is_empty())
    })
}

/// The name line `l` declares, read from its code (see [`code_of`]: no comment in the
/// way), after any case's labels on it (`case 1: int x = f();`); None for a literal or
/// block comment not closed in the line, or no declaration. Its spaces read as one each
/// (a block comment leaves one where it was: `int x /* c */ = 0;`; a masked literal has
/// none).
fn declared_in(l: &str) -> Option<String> {
    let code = code_of(l)?.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut t = code.as_str();
    while t.starts_with("case ") || t.starts_with("default") {
        // (Its literals masked: a `: ` in a label's is not found.)
        let Some((_, r)) = t.split_once(": ") else {
            break;
        };
        t = r.trim_start();
    }
    declared_name(t).map(str::to_string)
}

/// Whether code `t` (a line's, see [`code_of`]) opens a case's block: `case K: {`.
fn case_block(t: &str) -> bool {
    t.strip_prefix("case ")
        .and_then(|r| r.split_once(": "))
        .is_some_and(|(_, rest)| rest == "{")
}

/// Whether declaration `t` (a line's code, trimmed) may declare more than one name: a
/// `,` outside brackets after its first `=` (or, with none, after its type's arguments).
fn several_names(t: &str) -> bool {
    let tail = match t.split_once(" = ") {
        Some((_, init)) => init,
        None => t.rsplit_once('>').map_or(t, |(_, r)| r),
    };
    let mut depth = 0i32;
    for c in tail.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

/// Whether code `t` ends in jump `jump` as a statement of its own: after nothing, a
/// label (`case 1: `) or a test (`if (c) `).
fn jump_alone(t: &str, jump: &str) -> bool {
    t.strip_suffix(jump).is_some_and(|lead| {
        let lead = lead.trim_start();
        lead.is_empty() || lead.ends_with(": ") || lead.ends_with(") ")
    })
}

/// Line `l` as a jump `break L;` to a label, ending it (`break L;`, `case 1: break L;`,
/// `if (c) break L;`): what comes before the jump, and the label.
fn labeled_break(l: &str) -> Option<(&str, &str)> {
    let body = l.strip_suffix('\n').unwrap_or(l);
    let (lead, label) = body.strip_suffix(';')?.rsplit_once("break ")?;
    let t = lead.trim_start();
    let alone = t.is_empty() || t.ends_with(": ") || t.ends_with(") ");
    (alone && is_name(label) && code_of(lead).is_some()).then_some((lead, label))
}

/// The blocks of a method's lines: for each line, the lines opening the blocks it is in
/// (outermost first), and for each line opening one, the line closing it.
struct Spans {
    within: Vec<Vec<usize>>,
    close: HashMap<usize, usize>,
}

impl Spans {
    /// `lines`' blocks, by their braces outside literals and comments; None where they do
    /// not pair, or a literal or block comment runs past its line.
    fn of(lines: &[String]) -> Option<Spans> {
        let mut open: Vec<usize> = Vec::new();
        let mut within = Vec::with_capacity(lines.len());
        let mut close = HashMap::new();
        for (k, l) in steps(lines.iter().enumerate()) {
            within.push(open.clone());
            for c in code_of(l)?.chars() {
                match c {
                    '{' => open.push(k),
                    '}' => {
                        close.insert(open.pop()?, k);
                    }
                    _ => {}
                }
            }
        }
        (within.len() == lines.len()).then_some(Spans { within, close })
    }

    /// Whether `break label;` on line `k` leaves a `switch` it is in to where it goes on:
    /// the innermost block of a loop or `switch` around it a `switch` (no block labeled
    /// `label` within that), after whose end only labeled blocks end, the last `label`'s.
    fn leaves_switch_to(&self, lines: &[String], k: usize, label: &str) -> bool {
        let Some(around) = self.within.get(k) else {
            return false;
        };
        let mut switch = None;
        for &o in around.iter().rev() {
            let Some(head) = lines.get(o) else {
                return false;
            };
            let (labels, rest) = labeled(head.trim());
            if labels.contains(&label) {
                return false;
            }
            let looped = rest.starts_with("for (")
                || rest.starts_with("while (")
                || rest == "do {"
                || rest.contains("->")
                || rest.starts_with("new ")
                || rest.contains(" new ");
            if looped {
                return false;
            }
            if rest.starts_with("switch (") {
                switch = Some(o);
                break;
            }
        }
        let Some(end) = switch.and_then(|s| self.close.get(&s)) else {
            return false;
        };
        // Past the `switch`'s end: only ends of labeled blocks, to `label`'s.
        for (j, l) in lines.iter().enumerate().skip(end + 1) {
            let t = l.trim();
            if t.is_empty() || t.starts_with("//") {
                continue;
            }
            if t != "}" {
                return false;
            }
            let Some(&o) = self.within.get(j).and_then(|w| w.last()) else {
                return false;
            };
            let Some((labels, rest)) = lines.get(o).map(|h| labeled(h.trim())) else {
                return false;
            };
            if rest != "{" || labels.is_empty() || self.close.get(&o) != Some(&j) {
                return false;
            }
            if labels.contains(&label) {
                return true;
            }
        }
        false
    }

    /// The innermost loop or `switch` line `k` is in (the line opening it), where none
    /// between is a lambda's or a class's.
    fn breaks_to(&self, lines: &[String], k: usize) -> Option<usize> {
        for &o in self.within.get(k)?.iter().rev() {
            let rest = without_labels(lines.get(o)?.trim());
            if rest.contains("->") || rest.starts_with("new ") || rest.contains(" new ") {
                return None;
            }
            let looped = rest.starts_with("for (") || rest.starts_with("while (") || rest == "do {";
            if looped || rest.starts_with("switch (") {
                return Some(o);
            }
        }
        None
    }

    /// A `switch` (the lines opening and closing it) with no `default` and no label, its
    /// cases written `case K: ..` (no `->`), right in a labeled block with statements after
    /// it to the block's end (the line closing the block), where no way out of the `switch`
    /// goes on to them: its last case ends in a jump (`return`, `throw`, `continue`, a
    /// `break` to a block around it) as its own last statement, no `break;` leaves it, and
    /// none of those statements is a `break;` (in the `switch` it would leave it). With it,
    /// whether those statements surely complete normally, a statement of a line's own
    /// last (where not known, no `break` is written after them: as the last case, none is
    /// needed).
    fn defaulted(&self, lines: &[String]) -> Option<(usize, usize, usize, bool)> {
        steps(0..lines.len()).find_map(|s| self.defaulted_at(lines, s))
    }

    /// [`Self::defaulted`] for the `switch` opened by line `s`, if it is one.
    fn defaulted_at(&self, lines: &[String], s: usize) -> Option<(usize, usize, usize, bool)> {
        let code = |l: &str| code_of(l).map(|c| c.trim().to_string());
        let l = lines.get(s)?;
        let (own, head) = labeled(l.trim());
        if !own.is_empty() || !head.starts_with("switch (") {
            return None;
        }
        let (Some(&c), Some(&b)) = (self.close.get(&s), self.within.get(s)?.last()) else {
            return None;
        };
        let (labels, rest) = labeled(lines.get(b)?.trim());
        let &e = self.close.get(&b)?;
        if rest != "{" || labels.is_empty() || lines.get(e).is_none_or(|x| x.trim() != "}") {
            return None;
        }
        // Labels of the blocks around the `switch`: a `break` to one leaves it past
        // the statements after it.
        let around: Vec<&str> = self
            .within
            .get(s)?
            .iter()
            .filter_map(|&o| lines.get(o))
            .flat_map(|h| labeled(h.trim()).0)
            .collect();
        let case = indent(l) + 4;
        let mut last = None;
        for k in s + 1..c {
            let x = lines.get(k)?;
            let t = code(x)?;
            if t.is_empty() {
                continue;
            }
            let label = t.starts_with("case ") || t.starts_with("default");
            if indent(x) == case && label && (mentions(&t, "default") || t.contains("->")) {
                return None;
            }
            // A `break;` anywhere: only one ending its line, of a loop or `switch` in this
            // one.
            if bare_break(&t) {
                let inner = self.breaks_to(lines, k).is_some_and(|o| o != s);
                if !(t.ends_with("break;") && inner && jump_alone(&t, "break;")) {
                    return None;
                }
            }
            last = Some(k);
        }
        // The last case's last statement, of the case's own: a jump past the statements
        // after.
        let lk = last?;
        let t = code(lines.get(lk)?)?;
        let last = if t == "}" {
            // The end of the last case's block `case K: {`: the statement before it, right
            // in that block.
            let &o = self.within.get(lk)?.last()?;
            let opener = lines.get(o)?;
            if indent(opener) != case || !case_block(&code(opener)?) {
                return None;
            }
            let before = (o + 1..lk).rev().find(|&k| {
                code(lines.get(k).map_or("", |x| x.as_str())).is_some_and(|t| !t.is_empty())
            })?;
            if lines.get(before).is_none_or(|x| indent(x) != case + 4) {
                return None;
            }
            code(lines.get(before)?)?
        } else if indent(lines.get(lk)?) == case && t.starts_with("case ") {
            // `case K: jump;`
            t.rsplit_once(": ").map(|(_, j)| j.to_string())?
        } else {
            // A case's statements written after its label, the last of them.
            if indent(lines.get(lk)?) != case + 4 || t.starts_with('}') {
                return None;
            }
            t
        };
        let to_around = last
            .strip_prefix("break ")
            .and_then(|j| j.strip_suffix(';'))
            .is_some_and(|x| around.contains(&x));
        let leaves = (ends_in_jump(&last) && !last.starts_with("break ")) || to_around;
        if !leaves || c + 1 >= e {
            return None;
        }
        let post = lines.get(c + 1..e)?;
        let codes: Vec<String> = post.iter().filter_map(|x| code(x)).collect();
        if codes.len() != post.len() || codes.iter().any(|t| bare_break(t)) {
            return None;
        }
        // What the `switch`'s block declares right in it (a case not in a block of its
        // own): in its `default` block, not declared again or named for another.
        let own: Vec<String> = (s + 1..c)
            .filter(|&k| self.within.get(k).and_then(|w| w.last()) == Some(&s))
            .filter_map(|k| declared_in(lines.get(k)?))
            .collect();
        if codes
            .iter()
            .any(|t| line_names(t).iter().any(|n| own.contains(n)))
        {
            return None;
        }
        // Surely completing normally: a statement of its line's own, last, after one
        // ended (no line of it before), no jump, no block's end, no compound statement
        // or label, its brackets its own.
        let mut written = codes.iter().filter(|t| !t.is_empty()).rev();
        let end = written.next()?;
        let whole = written
            .next()
            .is_none_or(|t| t.ends_with(';') || t.ends_with('{') || t.ends_with('}'));
        let compound = [
            "if (",
            "else",
            "while (",
            "for (",
            "do ",
            "switch (",
            "synchronized (",
            "try",
        ]
        .iter()
        .any(|w| end.starts_with(w));
        let plain = end.ends_with(';')
            && !end.starts_with('}')
            && !ends_in_jump(end)
            && !compound
            && labeled(end).0.is_empty()
            && balanced_group(end);
        Some((s, c, e, whole && plain))
    }

    /// In a case's block `case K: {` ending in `break;` (of the `switch`), the last
    /// `if (c) { ..; break; }` right in it (no `else`, its own statements ending in that
    /// `break`): the lines of the `if`, of its end and of the case's `break`. Both leave
    /// the `switch`, so the `if` can take what follows it as its `else`, the one `break`
    /// after (after the reference decompiler's `SwitchBreakVisitor.ExtractCommonBreak`).
    fn common_break(&self, lines: &[String]) -> Option<(usize, usize, usize)> {
        let code = |k: usize| {
            lines
                .get(k)
                .and_then(|l| code_of(l))
                .map(|c| c.trim().to_string())
        };
        for (o, l) in steps(lines.iter().enumerate()) {
            if !code_of(l).is_some_and(|t| case_block(t.trim())) {
                continue;
            }
            let Some(&c) = self.close.get(&o) else {
                continue;
            };
            let at = indent(l) + 4;
            // The case's last statement: `break;`, of the `switch`.
            let Some(end) = (o + 1..c)
                .rev()
                .find(|&k| code(k).is_none_or(|t| !t.is_empty()))
            else {
                continue;
            };
            let switch = self.within.get(o).and_then(|w| w.last()).copied();
            let ends = code(end).as_deref() == Some("break;")
                && lines.get(end).is_some_and(|x| indent(x) == at)
                && switch.is_some()
                && self.breaks_to(lines, end) == switch;
            if !ends {
                continue;
            }
            // The last `if` right in the block whose statements end in its own `break;`.
            let found = (o + 1..end).rev().find_map(|i| {
                let head = lines.get(i)?;
                let h = code(i)?;
                if indent(head) != at || !h.starts_with("if (") || !h.ends_with(") {") {
                    return None;
                }
                let &e = self.close.get(&i)?;
                if code(e)? != "}" || e >= end {
                    return None;
                }
                let last = (i + 1..e)
                    .rev()
                    .find(|&k| code(k).is_none_or(|t| !t.is_empty()))?;
                let broken = code(last).as_deref() == Some("break;")
                    && lines.get(last).is_some_and(|x| indent(x) == at + 4);
                // No comment after code on the lines changed (it would go with them).
                let bare = [i, last, e].iter().all(|&k| {
                    lines.get(k).is_some_and(|x| {
                        let m = masked_literals(x);
                        !m.contains("//") && !m.contains("/*")
                    })
                });
                // Something left in one branch or the other.
                let lines_in = |r: std::ops::Range<usize>| {
                    r.filter(|&k| code(k).is_none_or(|t| !t.is_empty())).count()
                };
                let some = lines_in(i + 1..e) > 1 || lines_in(e + 1..end) > 0;
                (broken && bare && some).then_some((i, e, end))
            });
            if found.is_some() {
                return found;
            }
        }
        None
    }

    /// A block `L: {` (one label) no line names `L` in, whose lines' own declarations no
    /// line after it names: the lines opening and closing it.
    fn unnamed_block(&self, lines: &[String]) -> Option<(usize, usize)> {
        let names = |l: &str| code_of(l).map(|c| line_names(&c));
        for (o, l) in steps(lines.iter().enumerate()) {
            let (labels, rest) = labeled(l.trim());
            let [label] = labels.as_slice() else {
                continue;
            };
            let Some(&c) = self.close.get(&o) else {
                continue;
            };
            if rest != "{" || lines.get(c).is_none_or(|e| e.trim() != "}") {
                continue;
            }
            // (Each label is a name of its own: a jump to it names it.)
            let named = lines
                .iter()
                .enumerate()
                .any(|(j, x)| j != o && names(x).is_none_or(|n| n.iter().any(|n| n == label)));
            if named {
                continue;
            }
            let pad = indent(l);
            // (Several names in one declaration (`int a, b;`): not read, the block stays.)
            let several = lines.get(o + 1..c)?.iter().any(|x| {
                indent(x) == pad + 4
                    && declared_in(x).is_some()
                    && code_of(x).is_some_and(|c| several_names(c.trim()))
            });
            if several {
                continue;
            }
            let declared: Vec<String> = lines
                .get(o + 1..c)?
                .iter()
                .filter(|x| indent(x) == pad + 4)
                .filter_map(|x| declared_in(x))
                .collect();
            let later = lines
                .get(c + 1..)?
                .iter()
                .any(|x| names(x).is_none_or(|n| n.iter().any(|n| declared.contains(n))));
            if !later {
                return Some((o, c));
            }
        }
        None
    }
}

/// Line `l`'s code: its literals' contents written `_` a character (an escape `__`; the
/// quotes kept), its comments left out (`/* .. */` as a space, `//` to the end). None
/// where a literal or a block comment is not closed in the line (what follows is not
/// read). Not always as long as `l` (unlike [`masked_literals`]: comments shorten it, a
/// character not ASCII is one byte in it): its places are its own.
fn code_of(l: &str) -> Option<String> {
    let mut out = String::with_capacity(l.len());
    let mut chars = l.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' | '\'' => {
                out.push(c);
                loop {
                    match chars.next()? {
                        '\\' => {
                            chars.next()?;
                            out.push_str("__");
                        }
                        e if e == c => break,
                        _ => out.push('_'),
                    }
                }
                out.push(c);
            }
            '/' if chars.peek() == Some(&'/') => break,
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut star = false;
                loop {
                    let e = chars.next()?;
                    if star && e == '/' {
                        break;
                    }
                    star = e == '*';
                }
                out.push(' ');
            }
            _ => out.push(c),
        }
    }
    Some(out)
}

/// Whether statement `u` (no `;`) steps variable `name` as a `for` header's update can:
/// `i++`, `i--`, `++i`, `--i`, `i += v`, `i -= v`, `v` a number, or a name or a field
/// path that no line of `body` (the loop's) declares. (Declarations as the writer writes
/// them: one name each, on a line of its own; no pattern variables.)
fn steps_name(u: &str, name: &str, body: &[String]) -> bool {
    let bare = [
        format!("{name}++"),
        format!("{name}--"),
        format!("++{name}"),
        format!("--{name}"),
    ];
    if bare.iter().any(|b| b == u) {
        return true;
    }
    let Some(v) = u
        .strip_prefix(name)
        .and_then(|r| r.strip_prefix(" += ").or_else(|| r.strip_prefix(" -= ")))
    else {
        return false;
    };
    let number = v.strip_suffix('L').unwrap_or(v);
    if !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    let path = v.strip_prefix("this.").unwrap_or(v);
    let first = path.split('.').next().unwrap_or(path);
    path.split('.').all(is_name)
        && !body
            .iter()
            .any(|l| declared_name(l.trim()).is_some_and(|n| n == first))
}

/// Whether statement `s` (a line, trimmed) changes variable `name`: assigns it
/// (`i = ..`, `i op= ..`), steps it (`i++`, `--i`), or declares it again. (As the writer
/// writes them: no space between `++` and the name, no brackets round an assigned one.)
fn changes(s: &str, name: &str) -> bool {
    if declared_name(s).is_some_and(|n| n == name) {
        return true;
    }
    let m = masked_literals(s);
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
    m.match_indices(name).any(|(at, _)| {
        let ahead = m.get(..at).unwrap_or_default();
        let after = m.get(at + name.len()..).unwrap_or_default();
        if ahead.ends_with(|c: char| word(c) || c == '.') || after.starts_with(word) {
            return false;
        }
        let after = after.trim_start();
        let assigned = (after.starts_with('=') && !after.starts_with("=="))
            || [
                "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=",
            ]
            .iter()
            .any(|o| after.starts_with(o))
            || after.starts_with(">>>=");
        assigned || ahead.ends_with("++") || ahead.ends_with("--")
    })
}

/// Whether line `r` of `body` (a loop's, whose labels are `labels`) has no `continue`
/// that goes on with that loop: none, one of another label, or a bare one within a loop
/// nested in it.
fn continues_inner(body: &[String], r: usize, labels: &[&str]) -> bool {
    let Some(l) = body.get(r) else {
        return false;
    };
    let t = l.trim();
    if !mentions(&masked_literals(t), "continue") {
        return true;
    }
    let Some(target) = t.strip_prefix("continue").and_then(|c| c.strip_suffix(';')) else {
        // Elsewhere in a line than at its start: not read, so taken as going on.
        return false;
    };
    if let Some(x) = target.strip_prefix(' ') {
        return !labels.contains(&x);
    }
    if !target.is_empty() {
        return false;
    }
    // A bare one: within a loop between it and the body?
    let mut open = indent(l);
    for h in body.get(..r).unwrap_or_default().iter().rev() {
        let ht = h.trim();
        if ht.is_empty() || indent(h) >= open {
            continue;
        }
        open = indent(h);
        let s = without_labels(ht);
        let looped = s.starts_with("for (") || s.starts_with("while (") || s == "do {";
        if s.ends_with('{') && looped {
            return true;
        }
    }
    false
}

/// `text` (restructure mode, a method's) with each `if (c) { ..; break L; }` (no `else`)
/// after which the code goes on to the end of block `L: {` (each block it is in, up to
/// `L`'s, an `if`'s or `else`'s branch it is last in) written `if (c) { .. } else { R }`,
/// `R` the statements after it in its block: the `break` goes to where `R` ends all the
/// same (with no `R`, the `break` just goes). Such `if`s one after another (only comments
/// between, each comment going first in the branch after it) are written as one chain,
/// `if (a) { .. } else if (b) { .. } else { R }`. Then each `else { if .. }` holding one
/// `if` chain and nothing else is written `else if ..`, as the reference decompiler marks
/// an `else` holding one `if` (`IfRegionVisitor.markElseIfChains`). A block no jump names
/// any more is then left to [`switch_breaks`] to write without its label. (Blocks
/// indented 4 spaces a level.)
pub fn else_chains(text: &str) -> String {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    // One chain a round, from where the last one was (those before stay as they were:
    // what makes them so is before them or past the block each closes).
    let mut from = 0;
    for _ in steps(0..lines.len() + 1) {
        let Some(chain) = broken_chain(&lines, from) else {
            break;
        };
        let Some(written) = chain_written(&lines, &chain) else {
            break;
        };
        let (Some(&(first, _, _)), true) = (chain.ifs.first(), chain.end <= lines.len()) else {
            break;
        };
        // What it writes is work as well (the statements after it go a level in).
        if !spend_text(&written.concat()) || !spend_moved(lines.len().saturating_sub(chain.end)) {
            break;
        }
        lines.splice(first..chain.end, written);
        from = first + 1;
    }
    // `if (c) break L;` with code after it to the end of `L`: `if (!c) { .. }`.
    let mut from = 0;
    for _ in steps(0..lines.len() + 1) {
        let Some((i, end, c)) = break_skipping(&lines, from) else {
            break;
        };
        let Some(line) = lines.get(i) else {
            break;
        };
        let pad = " ".repeat(indent(line));
        let nl = if line.ends_with('\n') { "\n" } else { "" };
        let mut written = vec![format!("{pad}if ({}) {{{nl}", negated(&c))];
        written.extend(lines.get(i + 1..end).unwrap_or_default().iter().map(|l| {
            if l.trim().is_empty() {
                l.clone()
            } else {
                format!("    {l}")
            }
        }));
        written.push(format!("{pad}}}{nl}"));
        if !spend_text(&written.concat()) || !spend_moved(lines.len().saturating_sub(end)) {
            break;
        }
        lines.splice(i..end, written);
        from = i + 1;
    }
    // `} else {` round one `if` chain alone: `} else if`.
    let mut from = 0;
    for _ in steps(0..lines.len() + 1) {
        let Some((k, f, z)) = lone_else_if(&lines, from) else {
            break;
        };
        if !(k < f && f < z && z + 1 < lines.len()) {
            break;
        }
        let pad = indent(lines.get(k).map_or("", |l| l.as_str()));
        let Some(head) = lines.get(f).map(|l| l.trim_start().to_string()) else {
            break;
        };
        // `} else if (..) {`, the comments before the `if` going first in its branch, the
        // chain's lines a level out, without the `else`'s own closing.
        if !spend_text(&lines.get(k..=z + 1).unwrap_or_default().concat()) {
            break;
        }
        let notes: Vec<String> = lines.drain(k + 1..f).collect();
        let f = f - notes.len();
        let z = z - notes.len();
        if let Some(l) = lines.get_mut(k) {
            *l = format!("{}}} else {head}", " ".repeat(pad));
        }
        lines.remove(z + 1);
        lines.remove(f);
        let z = z - 1;
        for l in lines.iter_mut().take(z + 1).skip(f) {
            if let Some(t) = l.strip_prefix("    ") {
                *l = t.to_string();
            }
        }
        lines.splice(f..f, notes);
        from = k + 1;
    }
    lines.concat()
}

/// For [`else_chains`]: the deepest indent an `if` it rewrites may have. Each rewrite
/// takes the statements after the `if` a level in; past this, the `break`s stay, so `if`s
/// and statements taking turns are not nested without end (each level costing a pass
/// over all after it).
const DEEPEST_ELSE: usize = 4 * 40;

/// For [`else_chains`]: `if`s one after another in a block, each ending in `break L;`
/// (its line, the `if`'s, and the `if`'s `}`), and the line closing their block.
struct Chain {
    ifs: Vec<(usize, usize, usize)>,
    end: usize,
}

/// The line after `i` of `lines` closing what `i` opens (the first one after it, not
/// blank, indented no further), where it is indented as `i`.
fn block_close(lines: &[String], i: usize) -> Option<usize> {
    let pad = indent(lines.get(i)?);
    let c = steps(i + 1..lines.len()).find(|&e| {
        lines
            .get(e)
            .is_some_and(|l| !l.trim().is_empty() && indent(l) <= pad)
    })?;
    (indent(lines.get(c)?) == pad).then_some(c)
}

/// For [`else_chains`]: whether line `i` of `lines` is an `if` (no `else`) whose branch
/// ends in `break label;` with code before it: that `break`'s line and the `if`'s `}`,
/// with the label.
fn broken_branch(lines: &[String], i: usize) -> Option<(usize, usize, &str)> {
    let comment = |l: &str| l.trim().is_empty() || l.trim().starts_with("//");
    let line = lines.get(i)?;
    let t = line.trim();
    // (The line is kept as it is: literals in it are no matter.)
    if !(t.starts_with("if (") && t.ends_with(") {")) || code_of(line).is_none() {
        return None;
    }
    let q = indent(line);
    if q > DEEPEST_ELSE {
        return None;
    }
    let close = block_close(lines, i)?;
    if lines.get(close).map(|l| l.trim()) != Some("}") {
        return None;
    }
    // Its last statement: `break L;`, with code before it in the branch.
    let brk = steps((i + 1..close).rev()).find(|&k| lines.get(k).is_some_and(|l| !comment(l)))?;
    let b = lines.get(brk)?;
    let label = b.trim().strip_prefix("break ")?.strip_suffix(';')?;
    let more = steps(i + 1..brk).any(|k| lines.get(k).is_some_and(|l| !comment(l)));
    let bare = code_of(b).is_some_and(|c| c.trim() == b.trim());
    (is_name(label) && indent(b) == q + 4 && bare && more).then_some((brk, close, label))
}

/// For [`else_chains`]: the first chain from line `from` on whose block's end the code
/// after it goes on to the end of block `L: {`.
fn broken_chain(lines: &[String], from: usize) -> Option<Chain> {
    let comment = |l: &str| l.trim().is_empty() || l.trim().starts_with("//");
    // The `if`s of a chain whose end does not reach its label's: they share that end and
    // that label, so none of them starts one either (those within their branches may).
    let mut past = std::collections::HashSet::new();
    for i in steps(from..lines.len()) {
        if past.contains(&i) {
            continue;
        }
        let Some((brk, close, label)) = broken_branch(lines, i) else {
            continue;
        };
        let q = lines.get(i).map_or(0, |l| indent(l));
        // The `if`s after it, only comments between, ending in a `break` of the same block.
        let mut ifs = vec![(i, brk, close)];
        let mut last = close;
        for _ in steps(0..lines.len()) {
            let Some(next) =
                steps(last + 1..lines.len()).find(|&k| lines.get(k).is_some_and(|l| !comment(l)))
            else {
                break;
            };
            match broken_branch(lines, next) {
                Some((b, c, l))
                    if l == label && lines.get(next).is_some_and(|x| indent(x) == q) =>
                {
                    ifs.push((next, b, c));
                    last = c;
                }
                _ => break,
            }
        }
        // Out from them: each block they are in closes right after its statements (only
        // `}` lines), up to `L`'s, each opened by an `if`'s or `else`'s branch.
        let Some(end) = steps(last + 1..lines.len()).find(|&e| {
            lines
                .get(e)
                .is_some_and(|l| !l.trim().is_empty() && indent(l) < q)
        }) else {
            continue;
        };
        if reaches_end(lines, end, label) == Some(true) {
            return Some(Chain { ifs, end });
        }
        past.extend(ifs.iter().map(|&(f, _, _)| f));
    }
    None
}

/// The lines of `chain` (from its first `if` to the end of its block, not that end's)
/// written as one `if` chain, the statements after it as its `else`.
fn chain_written(lines: &[String], chain: &Chain) -> Option<Vec<String>> {
    let comment = |l: &str| l.trim().is_empty() || l.trim().starts_with("//");
    let first = chain.ifs.first()?.0;
    let pad = " ".repeat(indent(lines.get(first)?));
    let nl = if lines.get(first)?.ends_with('\n') {
        "\n"
    } else {
        ""
    };
    let inner = |l: &String| {
        if l.trim().is_empty() {
            l.clone()
        } else {
            format!("    {l}")
        }
    };
    let mut out: Vec<String> = Vec::new();
    let mut after = first;
    for (n, &(i, brk, close)) in chain.ifs.iter().enumerate() {
        let head = lines.get(i)?;
        if n == 0 {
            out.push(head.clone());
        } else {
            out.push(format!("{pad}}} else {}", head.trim_start()));
            // The comments before it, first in its branch.
            out.extend(lines.get(after + 1..i)?.iter().map(inner));
        }
        out.extend(
            lines
                .get(i + 1..close)?
                .iter()
                .enumerate()
                .filter(|&(k, _)| i + 1 + k != brk)
                .map(|(_, l)| l.clone()),
        );
        after = close;
    }
    let rest = lines.get(after + 1..chain.end)?;
    if rest.iter().any(|l| !comment(l)) {
        out.push(format!("{pad}}} else {{{nl}"));
        out.extend(rest.iter().map(inner));
        out.push(format!("{pad}}}{nl}"));
    } else {
        out.push(format!("{pad}}}{nl}"));
        out.extend(rest.iter().cloned());
    }
    Some(out)
}

/// Whether the code at line `end` of `lines` (a `}` closing a block) goes on to the end
/// of block `label: {`: it closes that block, or an `if`'s or `else`'s branch whose next
/// line not blank does so in turn. (A loop's, a `try`'s, a `switch`'s or a case's
/// closing goes elsewhere.)
fn reaches_end(lines: &[String], end: usize, label: &str) -> Option<bool> {
    let mut at = end;
    for _ in steps(0..256) {
        let l = lines.get(at)?;
        if l.trim() != "}" {
            return Some(false);
        }
        let pad = indent(l);
        // The line opening it: the last before it at its indent ending with `{`.
        let open = steps((0..at).rev()).find(|&k| {
            lines
                .get(k)
                .is_some_and(|x| !x.trim().is_empty() && indent(x) <= pad)
        })?;
        let o = lines.get(open)?;
        let ot = o.trim();
        if indent(o) != pad || !ot.ends_with('{') {
            return Some(false);
        }
        if ot == format!("{label}: {{") {
            return Some(true);
        }
        let branch = (ot.starts_with("if (") && ot.ends_with(") {"))
            || ot == "} else {"
            || (ot.starts_with("} else if (") && ot.ends_with(") {"));
        if !branch {
            return Some(false);
        }
        // An `if`'s branch with an `else` after: the `else` is not taken from it.
        at = steps(at + 1..lines.len())
            .find(|&k| lines.get(k).is_some_and(|x| !x.trim().is_empty()))?;
    }
    None
}

/// `text` (restructure mode, a method's) with each loop body ending in `if (c) { S
/// continue; } break;` written ending in `if (!c) break; S` (and `if (c) continue;
/// break;` in `if (!c) break;`): where `c` holds the loop goes on after `S`, where it
/// does not the loop ends, either way. The `continue` and the `break` are of that loop
/// (no label, or one of its own). What is left at the body's end (an `i++`) may then
/// make the loop a `for` ([`for_loops`]). (Blocks indented 4 spaces a level.)
pub fn loop_tails(text: &str) -> String {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    let mut from = 0;
    for _ in steps(0..lines.len() + 1) {
        let Some((h, first, end, written)) = loop_tail(&lines, from) else {
            break;
        };
        // What it writes, and the lines after it moved, are work as well.
        let moved = lines.len().saturating_sub(end);
        if !spend_text(&written.concat()) || !spend_moved(moved) || end > lines.len() {
            break;
        }
        lines.splice(first..end, written);
        // Loops within this one (headed between it and the rewrite) are looked at next.
        from = h + 1;
    }
    lines.concat()
}

/// For [`loop_tails`]: the first loop from line `from` on whose body ends so: its
/// header's line, the lines it rewrites (from the `if` to the `break`, inclusive:
/// `first..end`) and what they become.
fn loop_tail(lines: &[String], from: usize) -> Option<(usize, usize, usize, Vec<String>)> {
    let comment = |l: &str| l.trim().is_empty() || l.trim().starts_with("//");
    for h in steps(from..lines.len()) {
        let Some(head) = lines.get(h) else {
            continue;
        };
        let (labels, rest) = labeled(head.trim());
        let looped = (rest.starts_with("while (") || rest.starts_with("for ("))
            && rest.ends_with(") {")
            || rest == "do {";
        if !looped || code_of(head).is_none() {
            continue;
        }
        let q = indent(head);
        let Some(e) = block_close(lines, h) else {
            continue;
        };
        let own = |jump: &str, word: &str| {
            jump.strip_prefix(word).is_some_and(|r| {
                r == ";"
                    || r.strip_prefix(' ')
                        .and_then(|r| r.strip_suffix(';'))
                        .is_some_and(|l| labels.contains(&l))
            })
        };
        // The body's last statement: a `break` of this loop.
        let Some(b) = steps((h + 1..e).rev()).find(|&k| lines.get(k).is_some_and(|l| !comment(l)))
        else {
            continue;
        };
        let bl = lines.get(b)?;
        if indent(bl) != q + 4 || !own(bl.trim(), "break") {
            continue;
        }
        let brk = bl.trim();
        // The statement before it.
        let Some(t) = steps((h + 1..b).rev()).find(|&k| lines.get(k).is_some_and(|l| !comment(l)))
        else {
            continue;
        };
        let tl = lines.get(t)?;
        if indent(tl) != q + 4 || code_of(tl).is_none() {
            continue;
        }
        let pad = " ".repeat(q + 4);
        let nl = if bl.ends_with('\n') { "\n" } else { "" };
        // `if (c) continue;`
        if let Some((c, jump)) = jump_if(tl.trim())
            && own(jump, "continue")
        {
            let mut written = vec![format!("{pad}if ({}) {brk}{nl}", negated(c))];
            written.extend(lines.get(t + 1..b)?.iter().cloned());
            return Some((h, t, b + 1, written));
        }
        // `if (c) { S continue; }`: its `}`, then the line opening it.
        if tl.trim() != "}" {
            continue;
        }
        let Some(o) = steps((h + 1..t).rev()).find(|&k| {
            lines
                .get(k)
                .is_some_and(|l| !l.trim().is_empty() && indent(l) <= q + 4)
        }) else {
            continue;
        };
        let ol = lines.get(o)?;
        let ot = ol.trim();
        let Some(c) = ot.strip_prefix("if (").and_then(|r| r.strip_suffix(") {")) else {
            continue;
        };
        if indent(ol) != q + 4 || !balanced(c) || code_of(ol).is_none() {
            continue;
        }
        let Some(j) = steps((o + 1..t).rev()).find(|&k| lines.get(k).is_some_and(|l| !comment(l)))
        else {
            continue;
        };
        let jl = lines.get(j)?;
        if indent(jl) != q + 8 || !own(jl.trim(), "continue") {
            continue;
        }
        let out = |l: &String| {
            if l.trim().is_empty() {
                l.clone()
            } else {
                l.get(4..).unwrap_or("").to_string()
            }
        };
        let mut written = vec![format!("{pad}if ({}) {brk}{nl}", negated(c))];
        written.extend(lines.get(o + 1..j)?.iter().map(out));
        written.extend(lines.get(j + 1..t)?.iter().map(out));
        written.extend(lines.get(t + 1..b)?.iter().cloned());
        return Some((h, o, b + 1, written));
    }
    None
}

/// For [`else_chains`]: the first `if (c) break L;` (no braces) from line `from` on with
/// code after it in its block, that block going on to the end of `L: {` (see
/// [`reaches_end`]): its line, the line closing its block, and `c`.
fn break_skipping(lines: &[String], from: usize) -> Option<(usize, usize, String)> {
    let comment = |l: &str| l.trim().is_empty() || l.trim().starts_with("//");
    // The end of the block last found at each indent (the same for every line of it
    // before that end), and whether an end reaches a label's: each found once.
    let mut ends: HashMap<usize, usize> = HashMap::new();
    let mut reached: HashMap<(usize, String), bool> = HashMap::new();
    for i in steps(from..lines.len()) {
        let Some(line) = lines.get(i) else {
            continue;
        };
        // (The test is kept as it is: literals in it are no matter.)
        let Some((c, jump)) = jump_if(line.trim()).filter(|_| code_of(line).is_some()) else {
            continue;
        };
        let Some(label) = jump
            .strip_prefix("break ")
            .and_then(|r| r.strip_suffix(';'))
            .filter(|l| is_name(l))
        else {
            continue;
        };
        let q = indent(line);
        if q > DEEPEST_ELSE {
            continue;
        }
        let known = ends.get(&q).copied().filter(|&e| e > i);
        let Some(end) = known.or_else(|| {
            steps(i + 1..lines.len()).find(|&e| {
                lines
                    .get(e)
                    .is_some_and(|l| !l.trim().is_empty() && indent(l) < q)
            })
        }) else {
            continue;
        };
        ends.insert(q, end);
        let code = steps(i + 1..end).any(|k| lines.get(k).is_some_and(|l| !comment(l)));
        if !code {
            continue;
        }
        let reaches = match reached.get(&(end, label.to_string())) {
            Some(&r) => r,
            None => {
                let r = reaches_end(lines, end, label) == Some(true);
                reached.insert((end, label.to_string()), r);
                r
            }
        };
        if reaches {
            return Some((i, end, c.to_string()));
        }
    }
    None
}

/// For [`else_chains`]: the first `} else {` from line `from` on whose block holds one
/// `if` chain and nothing else but line comments before it: its line, the `if`'s, and the
/// line closing that chain (the `else`'s own closing right after it).
fn lone_else_if(lines: &[String], from: usize) -> Option<(usize, usize, usize)> {
    'next: for k in steps(from..lines.len()) {
        let Some(line) = lines.get(k) else {
            continue;
        };
        if line.trim() != "} else {" {
            continue;
        }
        let q = indent(line);
        let note = |l: &str| indent(l) == q + 4 && l.trim().starts_with("//");
        let Some(f) = steps(k + 1..lines.len()).find(|&x| lines.get(x).is_some_and(|l| !note(l)))
        else {
            continue;
        };
        let Some(first) = lines.get(f) else {
            continue;
        };
        let ft = first.trim();
        if indent(first) != q + 4 || !(ft.starts_with("if (") && ft.ends_with(") {")) {
            continue;
        }
        // The chain: from `if`, each closing line `} else if (..) {` or `} else {` going on,
        // `}` ending it.
        let mut at = f;
        for _ in steps(0..lines.len()) {
            let Some(c) = block_close(lines, at) else {
                continue 'next;
            };
            let ct = lines.get(c).map_or("", |l| l.trim());
            if ct == "}" {
                let after = lines.get(c + 1);
                let closes = after.is_some_and(|l| indent(l) == q && l.trim() == "}");
                if closes {
                    return Some((k, f, c));
                }
                continue 'next;
            }
            let goes_on =
                ct == "} else {" || (ct.starts_with("} else if (") && ct.ends_with(") {"));
            if !goes_on {
                continue 'next;
            }
            at = c;
        }
    }
    None
}

/// `text` (restructure mode, a method's) with each `break X;` (`continue X;`) whose label
/// `X` is the innermost loop's (with no `switch` between for a `break`) written bare, as
/// Java reads a bare one so, and a loop's label no jump names any more taken away.
pub fn unlabel_jumps(text: &str) -> String {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    // Each block open: its indent, what it is, its label.
    let mut stack: Vec<(usize, Opened, Vec<String>)> = Vec::new();
    // Loops with a label: the line opening each, and the label.
    let mut loops: Vec<(usize, String)> = Vec::new();
    for k in steps(0..lines.len()) {
        let Some(line) = lines.get(k) else {
            break;
        };
        let t = line.trim().to_string();
        let ind = indent(line);
        if t.starts_with('}') {
            while stack.last().is_some_and(|top| top.0 >= ind) {
                stack.pop();
            }
        }
        // A jump naming a label ending the line (alone, after a label, or after a test
        // with no block): bare where Java takes the same target so.
        for kw in ["break", "continue"] {
            let Some((before, label)) = t
                .strip_suffix(';')
                .and_then(|h| h.rsplit_once(&format!("{kw} ")))
            else {
                continue;
            };
            let alone = before.is_empty() || before.ends_with(": ") || before.ends_with(") ");
            if !alone {
                continue;
            }
            let target = stack
                .iter()
                .rev()
                .find(|e| e.1 == Opened::Loop || (kw == "break" && e.1 == Opened::Switch));
            if target.is_some_and(|e| e.1 == Opened::Loop && e.2.iter().any(|l| l == label))
                && let Some(l) = lines.get_mut(k)
            {
                *l = l.replacen(&format!("{kw} {label};"), &format!("{kw};"), 1);
            }
        }
        if t.ends_with('{') {
            let (kind, labels) = opened(&t);
            if kind == Opened::Loop {
                loops.extend(labels.iter().map(|l| (k, l.to_string())));
            }
            stack.push((ind, kind, labels.iter().map(|l| l.to_string()).collect()));
        }
    }
    // A loop's label no jump names any more: taken away.
    let named: HashSet<String> = lines
        .iter()
        .filter_map(|l| {
            let t = l.trim().strip_suffix(';')?;
            ["break ", "continue "].iter().find_map(|kw| {
                let (b, label) = t.rsplit_once(kw)?;
                (b.is_empty() || b.ends_with(' ')).then(|| label.to_string())
            })
        })
        .collect();
    for (at, label) in loops {
        if !named.contains(label.as_str())
            && let Some(l) = lines.get_mut(at)
        {
            *l = l.replacen(&format!("{label}: "), "", 1);
        }
    }
    lines.concat()
}

/// Words that start a statement opening a block rather than a method.
const BLOCK_WORDS: &[&str] = &[
    "if ",
    "for ",
    "while ",
    "switch ",
    "synchronized ",
    "catch ",
    "try ",
    "else ",
    "do ",
    "}",
    "return ",
    "throw ",
];

/// The line of the header of the method holding line `a` of `lines`, `None` when that
/// is not found or a lambda or a block that is no statement's (a label's, a case's, a
/// bare one) lies between.
fn method_head(lines: &[String], a: usize) -> Option<usize> {
    head_of(lines, a, false)
}

/// The line of the header of the method holding line `a` of `lines`, as [`method_head`]
/// but through blocks that are no statement's (`L0: {`, `case 1: {`, `{`), as for what
/// is declared in the method.
fn method_head_through(lines: &[String], a: usize) -> Option<usize> {
    head_of(lines, a, true)
}

/// [`method_head`], through blocks that are no statement's where `through`.
fn head_of(lines: &[String], a: usize, through: bool) -> Option<usize> {
    let mut k = indent(lines.get(a)?);
    for (h, l) in steps(lines.get(..a)?.iter().enumerate().rev()) {
        let t = l.trim();
        if t.is_empty() || indent(l) >= k {
            continue;
        }
        k = indent(l);
        if t.contains("->") {
            return None;
        }
        // The statement after its labels (`L0: for (..) {`, `L0: {`).
        let t = without_labels(t);
        // (An assignment outside brackets: a statement; inside, an annotation's value.)
        if !t.ends_with('{')
            || outside_brackets(t, " = ")
            || BLOCK_WORDS.iter().any(|w| t.starts_with(w))
        {
            continue;
        }
        if t.contains('(') {
            return Some(h);
        }
        if !through {
            return None;
        }
    }
    None
}

/// Statement `t` without the labels before it (`L0: `, `C0008: `); a case's label
/// (`case 1:`) is no such label.
fn without_labels(t: &str) -> &str {
    labeled(t).1
}

/// The labels statement `t` starts with (`L0: L1: do {`: `L0`, `L1`), and the statement
/// after them.
fn labeled(t: &str) -> (Vec<&str>, &str) {
    let mut labels = Vec::new();
    let mut rest = t;
    while let Some((l, r)) = rest.split_once(": ")
        && is_name(l)
    {
        labels.push(l);
        rest = r.trim_start();
    }
    (labels, rest)
}

/// `s` with the contents of its string and character literals each written `_` (as
/// many bytes as they take), so that what is outside them keeps its place.
fn masked_literals(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for c in s.chars() {
        match quote {
            Some(q) if escaped || (c != q && c != '\\') => {
                escaped = false;
                out.extend(std::iter::repeat_n('_', c.len_utf8()));
            }
            Some(_) if c == '\\' => {
                escaped = true;
                out.push('_');
            }
            Some(_) => {
                quote = None;
                out.push(c);
            }
            None => {
                if c == '"' || c == '\'' {
                    quote = Some(c);
                }
                out.push(c);
            }
        }
    }
    out
}

/// Whether `pat` is in `s` outside its brackets and literals.
fn outside_brackets(s: &str, pat: &str) -> bool {
    let m = masked_literals(s);
    let mut depth = 0i32;
    for (k, c) in m.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ if depth == 0 && m.get(k..).is_some_and(|r| r.starts_with(pat)) => return true,
            _ => {}
        }
    }
    false
}

/// The return type of the method holding line `a` of `lines` (as written, with what
/// comes before it on its line, such as `public static`), `None` when that is not
/// found or a lambda lies between.
fn return_type(lines: &[String], a: usize) -> Option<&str> {
    let (head, _) = lines.get(method_head(lines, a)?)?.trim().split_once('(')?;
    head.rsplit_once(' ').map(|(ty, _)| ty)
}

/// Whether `e` (with its notes taken off) is a literal: a number, a character, a string,
/// `true`, `false` or `null`.
fn literal(e: &str) -> bool {
    let e = match e.split_once(" /*") {
        Some((v, n)) if n.ends_with("*/") && !n.contains("*/ ") => v,
        _ => e,
    };
    let n = e.strip_prefix('-').unwrap_or(e);
    // One quoted literal, whole: with its contents taken off, its two quotes alone.
    let quoted = |q: char| e.starts_with(q) && without_literals(e).is_some_and(|w| w.len() == 2);
    matches!(e, "true" | "false" | "null")
        || (n.starts_with(|c: char| c.is_ascii_digit())
            && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '.'))
        || quoted('\'')
        || quoted('"')
}

/// Names the method holding line `a` of `lines` declares before it: its parameters and
/// its variables (whose reading has no effect and nothing changes before `a`'s value).
fn locals_before(lines: &[String], a: usize) -> Vec<&str> {
    let Some(h) = method_head(lines, a) else {
        return Vec::new();
    };
    let mut out: Vec<&str> = Vec::new();
    if let Some(params) = lines
        .get(h)
        .and_then(|l| l.split_once('('))
        .and_then(|(_, r)| r.rsplit_once(')'))
        .map(|(p, _)| p)
    {
        for p in params.split(", ") {
            let p = p.split_once(" /*").map_or(p, |(v, _)| v);
            if let Some((_, n)) = p.trim().rsplit_once(' ') {
                out.push(n);
            }
        }
    }
    // (A line taken out declared a variable named nowhere now: it does not matter.)
    for l in steps(lines.get(h + 1..a).unwrap_or_default()) {
        if let Some(n) = declared_name(l.trim()) {
            out.push(n);
        }
    }
    out
}

/// `text` (restructure mode, a class's) with each variable declared with its value
/// (`T x = e;`) and named once after, by the next statement, written as that value there
/// where its type is no other: `return x;` of a method returning `T`, `T y = x;`, an
/// element of `new T[]{..}` after only literals and the method's variables. A variable
/// named by debug
/// information (in `kept`, or with a `// local` note in its block) is kept, and so is
/// one where control may come back (a line indented less closing no block). A variable
/// declared with a cast `null` and named nowhere after goes ([`dead_null`]).
pub fn inline_single_use(text: &str, kept: &HashSet<String>) -> String {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    let mut named: Vec<Vec<String>> = lines.iter().map(|l| line_names(l)).collect();
    let n = lines.len();
    // Lines taken out (left in place, passed over, linked around), each line's indent
    // (none for a blank one or one taken out), the lines naming each name, the labels
    // and the debug notes by the name they end with.
    let mut gone = vec![false; n];
    let mut prev: Vec<usize> = (0..n).map(|k| k.wrapping_sub(1)).collect();
    let mut next: Vec<usize> = (1..=n).collect();
    let mut indents = MinTree::new(lines.iter().map(|l| {
        if l.trim().is_empty() {
            usize::MAX
        } else {
            indent(l)
        }
    }));
    let mut occ: HashMap<String, Vec<usize>> = HashMap::new();
    for (k, ns) in named.iter().enumerate() {
        for w in ns {
            let at = occ.entry(w.clone()).or_default();
            if at.last() != Some(&k) {
                at.push(k);
            }
        }
    }
    let labels: Vec<usize> = (0..n)
        .filter(|&k| lines.get(k).is_some_and(|l| label_line(l.trim())))
        .collect();
    let mut notes: HashMap<String, Vec<usize>> = HashMap::new();
    for (k, l) in lines.iter().enumerate() {
        if let Some(r) = l.trim().strip_prefix("// local ")
            && let Some((_, x)) = r.rsplit_once(' ')
        {
            notes.entry(x.to_string()).or_default().push(k);
        }
    }
    let mut cur = (n > 0).then_some(0);
    while let Some(a) = cur
        && spend(1)
    {
        let live = Live {
            lines: &lines,
            named: &named,
            gone: &gone,
            next: &next,
            indents: &indents,
            occ: &occ,
            labels: &labels,
            notes: &notes,
        };
        // A cast `null` no statement after reads (left by a cast the compiler kept on a
        // copy): it cannot fail, so it does nothing.
        let done = if dead_null(&live, a, kept) {
            true
        } else if let Some((b, new)) = inlined_at(&live, a, kept) {
            let new_names = line_names(&new);
            if let Some(old) = named.get(b) {
                for w in old.iter().filter(|w| !new_names.contains(w)) {
                    if let Some(at) = occ.get_mut(w)
                        && let Ok(i) = at.binary_search(&b)
                        && spend(at.len() / 32 + 1)
                    {
                        at.remove(i);
                    }
                }
                for w in new_names.iter().filter(|w| !old.contains(w)) {
                    let at = occ.entry(w.clone()).or_default();
                    if let Err(i) = at.binary_search(&b)
                        && spend(at.len() / 32 + 1)
                    {
                        at.insert(i, b);
                    }
                }
            }
            if let Some(m) = named.get_mut(b) {
                *m = new_names;
            }
            if let Some(l) = lines.get_mut(b) {
                *l = new;
            }
            true
        } else {
            false
        };
        if !done {
            cur = next.get(a).copied().filter(|&k| k < n);
            continue;
        }
        // Line `a` taken out; the statement before may now be inlined in its turn.
        if let Some(g) = gone.get_mut(a) {
            *g = true;
        }
        indents.set(a, usize::MAX);
        let (p, q) = (
            prev.get(a).copied().unwrap_or(usize::MAX),
            next.get(a).copied().unwrap_or(n),
        );
        if let Some(x) = next.get_mut(p) {
            *x = q;
        }
        if let Some(x) = prev.get_mut(q) {
            *x = p;
        }
        cur = if p < n { Some(p) } else { (q < n).then_some(q) };
    }
    lines
        .iter()
        .zip(&gone)
        .filter(|(_, g)| !**g)
        .map(|(l, _)| l.as_str())
        .collect()
}

/// What [`dead_null`] and [`inlined_at`] look at: the lines (some taken out, the next
/// one there after each), the names each names, their indents, the lines naming each
/// name, the labels and the debug notes by the name they end with.
struct Live<'a> {
    lines: &'a [String],
    named: &'a [Vec<String>],
    gone: &'a [bool],
    next: &'a [usize],
    indents: &'a MinTree,
    occ: &'a HashMap<String, Vec<usize>>,
    labels: &'a [usize],
    notes: &'a HashMap<String, Vec<usize>>,
}

impl Live<'_> {
    /// The end of the block line `a` (indented `pad`) is in: the first line after
    /// indented less (or the end), `None` where that line closes no block.
    fn block_end(&self, a: usize, pad: usize) -> Option<usize> {
        let n = self.lines.len();
        let end = self.indents.first_below(a + 1, pad).unwrap_or(n);
        (end == n || self.lines.get(end)?.trim().starts_with('}')).then_some(end)
    }

    /// Whether some place of `at` (sorted) is in `a + 1..end`.
    fn any_in(at: &[usize], a: usize, end: usize) -> bool {
        at.get(at.partition_point(|&k| k <= a))
            .is_some_and(|&k| k < end)
    }

    /// Whether a debug note in `a + 1..end` ends with name `x`.
    fn noted(&self, x: &str, a: usize, end: usize) -> bool {
        self.notes.get(x).is_some_and(|at| Self::any_in(at, a, end))
    }

    /// The times lines there in `a + 1..end` name `x`, counted up to `most + 1`.
    fn uses(&self, x: &str, a: usize, end: usize, most: usize) -> usize {
        let at = self.occ.get(x).map(Vec::as_slice).unwrap_or_default();
        let from = at.partition_point(|&k| k <= a);
        let mut uses = 0;
        for &k in steps(at.get(from..).unwrap_or_default()) {
            if k >= end || uses > most {
                break;
            }
            if self.gone.get(k) != Some(&false) {
                continue;
            }
            uses += self
                .named
                .get(k)
                .map_or(0, |n| n.iter().filter(|w| *w == x).count());
        }
        uses
    }
}

/// Whether line `a` of `live.lines` declares a variable not in `kept` with a cast
/// `null` (`T x = (T) null;`) that no line after it in its block names (control coming
/// back to it nowhere: no label nor line indented less but the block's end).
fn dead_null(live: &Live, a: usize, kept: &HashSet<String>) -> bool {
    let Some(line) = live.lines.get(a) else {
        return false;
    };
    let t = line.trim();
    let Some((_, e)) = t.strip_suffix(';').and_then(|r| r.split_once(" = ")) else {
        return false;
    };
    let Some(x) = declared_name(t).filter(|x| !kept.contains(*x)) else {
        return false;
    };
    if cast_null(e).is_none() {
        return false;
    }
    let Some(end) = live.block_end(a, indent(line)) else {
        return false;
    };
    !Live::any_in(live.labels, a, end) && !live.noted(x, a, end) && live.uses(x, a, end, 0) == 0
}

/// For the declaration with a value at line `a` of `live.lines`: the line of the
/// statement taking that value instead, and that line so written.
fn inlined_at(live: &Live, a: usize, kept: &HashSet<String>) -> Option<(usize, String)> {
    let lines = live.lines;
    let n = lines.len();
    let line = lines.get(a)?;
    let t = line.trim();
    let (head, e) = t.strip_suffix(';')?.split_once(" = ")?;
    let x = declared_name(t).filter(|x| !kept.contains(*x))?;
    let ty = head.rsplit_once(' ')?.0;
    let pad = indent(line);
    // The next statement, at the same depth.
    let mut b = *live.next.get(a)?;
    while lines
        .get(b)
        .is_some_and(|l| l.trim().is_empty() || l.trim().starts_with("//"))
    {
        if !spend(1) {
            return None;
        }
        b = *live.next.get(b)?;
    }
    if b >= n {
        return None;
    }
    let bl = lines.get(b)?;
    if indent(bl) != pad {
        return None;
    }
    // Named once after, by that statement, and by no debug note of its block. (A label
    // after brings control back to where the value is no longer named.)
    let end = live.block_end(a, pad)?;
    if live.noted(x, a, end) || live.uses(x, a, end, 1) != 1 {
        return None;
    }
    let at = identifiers(bl)
        .iter()
        .find(|&&(_, w, m)| !m && w == x)
        .map(|&(i, _, _)| i)?;
    let bt = bl.trim();
    let before = bl.get(..at)?;
    let after = bl.get(at + x.len()..)?;
    let fits = if bt == format!("return {x};") {
        return_type(lines, a).is_some_and(|r| r == ty || r.ends_with(&format!(" {ty}")))
    } else if let Some((bh, bv)) = bt.strip_suffix(';').and_then(|r| r.split_once(" = ")) {
        let bty = bh.rsplit_once(' ').map_or("", |(y, _)| y);
        if bv == x {
            bty == ty
        } else {
            // An element of an array of `T` made with its elements (whatever the variable
            // holding it), a whole one, after only literals and the method's variables
            // (reading nothing else that its value could change, and doing nothing).
            let open = format!("new {ty}[]{{");
            let start = before.rfind(&open).map(|i| i + open.len());
            bv.starts_with(&open)
                && bv.ends_with('}')
                && start.is_some_and(|s| {
                    before.get(s..).is_some_and(|p| {
                        p.is_empty()
                            || p.strip_suffix(", ").is_some_and(|q| {
                                // (Looked for only here: the method read back once.)
                                let locals = locals_before(lines, a);
                                q.split(", ")
                                    .all(|w| literal(w) || (is_name(w) && locals.contains(&w)))
                            })
                    })
                })
                && (after.starts_with(", ") || after.starts_with('}'))
        }
    } else {
        false
    };
    if fits {
        return Some((b, format!("{before}{e}{after}")));
    }
    argument_at(lines, a, ty, e, before, after).map(|l| (b, l))
}

/// The type of value `e` where its text tells it: a literal's (`1` `int`, `1L` `long`,
/// `1.0f` `float`, `1.0d` `double`, `'a'` `char`, `true` `boolean`; a note after it
/// such as `/* 0x7f */` passed over), a primitive cast of one, a choice of two of one
/// type.
fn known_type(e: &str) -> Option<&'static str> {
    let e = e.trim();
    if let Some((c, rest)) = e.split_once(" ? ")
        && e.matches(" ? ").count() == 1
        && e.matches(" : ").count() == 1
        && balanced(c)
    {
        let (t, f) = rest.split_once(" : ")?;
        let (t, f) = (known_type(t)?, known_type(f)?);
        return (t == f).then_some(t);
    }
    let e = match e.split_once(" /* ") {
        Some((v, note)) if note.ends_with(" */") && !note.contains("*/ ") => v,
        _ => e,
    };
    const PRIMITIVES: [&str; 8] = [
        "int", "long", "short", "byte", "char", "boolean", "float", "double",
    ];
    if let Some(rest) = e.strip_prefix('(')
        && let Some((to, v)) = rest.split_once(") ")
        && let Some(&p) = PRIMITIVES.iter().find(|&&p| p == to)
    {
        return known_type(v).is_some().then_some(p);
    }
    if matches!(e, "true" | "false") {
        return Some("boolean");
    }
    if e.starts_with('\'') && without_literals(e).is_some_and(|w| w == "''") {
        return Some("char");
    }
    let n = e.strip_prefix('-').unwrap_or(e);
    if !n.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let hex = n.starts_with("0x") || n.starts_with("0X");
    let body = |s: &str, more: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || more.contains(c))
    };
    if let Some(v) = n.strip_suffix(['L', 'l']) {
        return body(v, "").then_some("long");
    }
    if !hex && let Some(v) = n.strip_suffix(['f', 'F']) {
        return body(v, ".-+").then_some("float");
    }
    if !hex && let Some(v) = n.strip_suffix(['d', 'D']) {
        return body(v, ".-+").then_some("double");
    }
    if !hex && (n.contains('.') || n.contains(['e', 'E'])) {
        return body(n, ".-+").then_some("double");
    }
    body(n, "").then_some("int")
}

/// Value `e` of a variable of type `ty` declared at line `a` of `lines`, written where
/// the next statement names it (`before` it, `after` it) when that is a whole argument
/// of a call, or the operand of a primitive cast that is one: where `e`'s type is known
/// to be `ty` (the call picks the same method) and only literals and the method's
/// variables come before it in the statement (nothing its value could change or that
/// could change it, run before it now). A choice of two constants cast is written with
/// each constant cast, as the reference decompiler does (`c ? (char) 1 : (char) 0`).
fn argument_at(
    lines: &[String],
    a: usize,
    ty: &str,
    e: &str,
    before: &str,
    after: &str,
) -> Option<String> {
    // (No assignment in it: it could change a variable named before it.)
    if known_type(e)? != ty || assigns(e) || !(after.starts_with(", ") || after.starts_with(')')) {
        return None;
    }
    let pad = indent(before);
    let head = before.get(pad..)?;
    let head = head.strip_prefix("return ").unwrap_or(head);
    // A primitive cast it is the operand of.
    let (head, cast) = match head.strip_suffix(") ").and_then(|h| h.rsplit_once('(')) {
        Some((h, to))
            if matches!(
                to,
                "int" | "long" | "short" | "byte" | "char" | "float" | "double"
            ) =>
        {
            (h, Some(to))
        }
        _ => (head, None),
    };
    let (callee, args) = head.split_once('(')?;
    let locals = locals_before(lines, a);
    let local = |w: &str| is_name(w) && locals.contains(&w);
    let parts: Vec<&str> = callee.split('.').collect();
    let callee_fits = match parts.as_slice() {
        [m] => is_name(m),
        [r, m] => is_name(m) && (*r == "this" || local(r)),
        _ => false,
    };
    let args_fit = args.is_empty()
        || args
            .strip_suffix(", ")
            .is_some_and(|q| q.split(", ").all(|w| literal(w) || local(w)));
    if !callee_fits || !args_fit {
        return None;
    }
    let value = match cast {
        None => e.to_string(),
        Some(to) => cast_value(e, to),
    };
    let cut = head.len().checked_add(cast.map_or(0, |t| t.len() + 3))?;
    let lead = before.get(..before.len().checked_sub(cut)?)?;
    Some(format!("{lead}{head}{value}{after}"))
}

/// Value `e` cast to primitive `to`: a choice of two `int` constants with each constant
/// so (`c ? (byte) 1 : (byte) 0`, `c ? 1L : 0L`; a hexadecimal one cast, as an `L` after
/// it would read its bits as a `long`'s), any other cast whole.
fn cast_value(e: &str, to: &str) -> String {
    let constant = |v: &str| -> Option<String> {
        let v = v.trim();
        let decimal = int_constant(v)?;
        Some(match to {
            "long" if decimal => format!("{v}L"),
            "float" if decimal => format!("{v}.0f"),
            "double" if decimal => format!("{v}.0d"),
            "int" => v.to_string(),
            _ => format!("({to}) {v}"),
        })
    };
    if let Some((c, rest)) = e.split_once(" ? ")
        && e.matches(" ? ").count() == 1
        && let Some((t, f)) = rest.split_once(" : ")
        && let (Some(t), Some(f)) = (constant(t), constant(f))
    {
        return format!("{c} ? {t} : {f}");
    }
    let ops = top_operators(e).unwrap_or_default();
    if ops.is_empty() && !e.contains(" ? ") {
        format!("({to}) {e}")
    } else {
        format!("({to}) ({e})")
    }
}

/// Whether `v` is an `int` constant written plainly (a sign, then digits, decimal or
/// hexadecimal; not octal, cast or noted): whether decimal, `None` when it is not one.
fn int_constant(v: &str) -> Option<bool> {
    let d = v.strip_prefix('-').unwrap_or(v);
    if let Some(h) = d.strip_prefix("0x").or_else(|| d.strip_prefix("0X")) {
        return (!h.is_empty() && h.bytes().all(|c| c.is_ascii_hexdigit())).then_some(false);
    }
    let digits = !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit());
    (digits && (d == "0" || !d.starts_with('0'))).then_some(true)
}

/// Whether expression `e` assigns (`=`, `op=`, `++`, `--`) outside its literals.
fn assigns(e: &str) -> bool {
    let Some(bare) = without_literals(e) else {
        return true;
    };
    bare.contains("++")
        || bare.contains("--")
        || [
            " = ", "+= ", "-= ", "*= ", "/= ", "%= ", "&= ", "|= ", "^= ", "<<= ", ">>= ",
        ]
        .iter()
        .any(|o| bare.contains(o))
}

/// For the bare declaration at line `d` of `seen.lines`: the line of the assignment to
/// declare it at instead, and that line so declaring.
fn declared_at_assign(seen: &Seen, d: usize) -> Option<(usize, String)> {
    let lines = seen.lines;
    if seen.gone.get(d) != Some(&false) {
        return None;
    }
    let line = lines.get(d)?;
    let t = line.trim();
    if t.contains(" = ") {
        return None;
    }
    let name = declared_name(t)?;
    let ty = t.strip_suffix(';')?.rsplit_once(' ')?.0;
    let di = indent(line);
    // The block's end: a line indented less, closing it (one that does not, or a label
    // before, may bring control back).
    let end = seen.indents.first_below(d + 1, di).unwrap_or(lines.len());
    if end < lines.len() && !lines.get(end)?.trim().starts_with('}') {
        return None;
    }
    let l = seen.labels.partition_point(|&k| k <= d);
    if seen.labels.get(l).is_some_and(|&k| k < end) {
        return None;
    }
    let mut first = None;
    let mut last = d;
    let at = seen.occ.get(name).map(Vec::as_slice).unwrap_or_default();
    let from = at.partition_point(|&k| k <= d);
    for &k in steps(at.get(from..).unwrap_or_default()) {
        if k >= end {
            break;
        }
        // (Lines taken out are all before `d`.)
        // Declared again: left as it is.
        if declared_name(lines.get(k)?.trim()) == Some(name) {
            return None;
        }
        first.get_or_insert(k);
        last = k;
    }
    let a = first?;
    let al = lines.get(a)?;
    let ai = indent(al);
    let rhs = al
        .trim()
        .strip_prefix(name)?
        .strip_prefix(" = ")?
        .strip_suffix(';')?;
    if ai < di || line_names(rhs).iter().any(|w| w == name) {
        return None;
    }
    // Named past the assignment's block: left as it is.
    if seen.indents.min(a + 1, last + 1) < ai {
        return None;
    }
    let pad = al.get(..ai).unwrap_or("");
    let end = if al.ends_with('\n') { "\n" } else { "" };
    if last == a && call(rhs) {
        return Some((a, format!("{pad}{rhs};{end}")));
    }
    Some((a, format!("{pad}{ty} {name} = {rhs};{end}")))
}

/// Test `c` of a boolean against a constant (`x != false`, `x == true`, `x == false`,
/// `x != true`) as the boolean: `x`, or `x` negated; `None` for another.
fn bool_test(c: &str) -> Option<String> {
    let (x, holds) = [
        (" != false", true),
        (" == true", true),
        (" == false", false),
        (" != true", false),
    ]
    .iter()
    .find_map(|&(end, holds)| c.strip_suffix(end).map(|x| (x, holds)))?;
    // `x` all of the left operand: what it holds binds no looser than `==`.
    let ops = top_operators(x)?;
    if !balanced(x) || !ops.iter().all(|o| binds(o).is_some_and(|b| b >= 8)) {
        return None;
    }
    // Its brackets, as long as they hold it all, are the test's own.
    let mut x = x;
    while let Some(inner) = x
        .strip_prefix('(')
        .and_then(|r| r.strip_suffix(')'))
        .filter(|r| balanced(r))
    {
        x = inner;
    }
    Some(if holds { x.to_string() } else { negated(x) })
}

/// Line `t` (trimmed) opening an `if` (`if (c) {` or `} else if (c) {`) or a `while`
/// (`while (c) {`): what comes before the test, and the test.
fn test_head(t: &str) -> Option<(&'static str, &str)> {
    let c = t.strip_suffix(") {")?;
    let (head, c) = ["if (", "} else if (", "while ("]
        .iter()
        .find_map(|&h| c.strip_prefix(h).map(|c| (h, c)))?;
    balanced(c).then_some((head, c))
}

/// Line `t` (trimmed) an `if` with no braces whose statement is a jump (`if (c) break L;`,
/// `continue`, `return`, `throw`): the test and the statement.
fn jump_if(t: &str) -> Option<(&str, &str)> {
    let r = t.strip_prefix("if (")?;
    // The test ends at the first `) ` closing all it opened.
    let k = r
        .match_indices(") ")
        .map(|(k, _)| k)
        .find(|&k| r.get(..k).is_some_and(|c| !c.is_empty() && balanced(c)))?;
    let (c, s) = (r.get(..k)?, r.get(k + 2..)?);
    let jump = ["break", "continue", "return", "throw"].iter().any(|w| {
        s.strip_prefix(w)
            .is_some_and(|x| x.starts_with(';') || x.starts_with(' '))
    });
    // One statement: no `;` but its last outside literals.
    let one = without_literals(s).is_some_and(|b| b.find(';') == b.len().checked_sub(1));
    (jump && one && balanced(s)).then_some((c, s))
}

/// Test `e` as an operand of `||`: in brackets unless only operators binding tighter
/// than `&&`, or `||` itself, join it at the top (`a && b` is bracketed for the reader,
/// as the reference writes it).
fn or_operand(e: &str) -> String {
    match top_operators(e) {
        Some(ops)
            if ops
                .iter()
                .all(|o| *o == "||" || binds(o).is_some_and(|b| b >= 5)) =>
        {
            e.to_string()
        }
        _ => format!("({e})"),
    }
}

/// The line opening the block that holds line `k` (indented `ind`) of `lines`: the
/// nearest one before it indented less (an empty line is no opening); 0 for none.
fn holder(lines: &[String], k: usize, ind: usize) -> usize {
    (0..k)
        .rev()
        .steps()
        .find(|&j| {
            lines.get(j).is_some_and(|l| {
                let t = l.trim_end_matches(['\n', '\r']);
                !t.trim().is_empty() && t.len() - t.trim_start_matches(' ').len() < ind
            })
        })
        .unwrap_or(0)
}

/// Test `e` as an operand of `&&`: bracketed when what it holds binds looser.
fn and_operand(e: &str) -> String {
    match top_operators(e) {
        Some(ops) if ops.iter().all(|o| binds(o).is_some_and(|b| b >= 4)) => e.to_string(),
        _ => format!("({e})"),
    }
}

/// Whether statement `s` (a line, trimmed) declares a variable: `T name;` or
/// `T name = ..;`, `T` a type (no call, no keyword ahead of it but `final`).
fn declares(s: &str) -> bool {
    let Some(head) = s.strip_suffix(';') else {
        return false;
    };
    let head = head.split_once(" = ").map_or(head, |(h, _)| h);
    let Some((ty, name)) = head.rsplit_once(' ') else {
        return false;
    };
    let ty = ty.strip_prefix("final ").unwrap_or(ty);
    let first = ty.split(['<', '[', ' ', '.']).next().unwrap_or("");
    // A primitive type, or a class one (names, dots, type arguments, array brackets).
    let primitive = matches!(
        first,
        "int" | "long" | "short" | "byte" | "char" | "boolean" | "float" | "double"
    );
    let class = is_name(first)
        && ty
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_$.<>[], ?&".contains(c));
    is_name(name) && (primitive || class)
}

/// The type variable `z` is declared with in the method holding line `before` of
/// `lines`, before it (`T z;`, `T z = e;`, the nearest; else a parameter `T z`), `final`
/// taken off; `None` when not found (a lambda between: its parameters are not read).
fn declared_type(lines: &[String], before: usize, z: &str) -> Option<String> {
    let h = method_head_through(lines, before)?;
    let bare = |ty: &str| without_modifiers(ty).to_string();
    // Only a declaration in a block still open at `before` (one indented no further than
    // any line between: a block closed since is indented further than its `}`).
    let mut open = lines.get(before).map_or(0, |l| indent(l));
    let local = lines.get(h + 1..before)?.iter().rev().find_map(|l| {
        let t = l.trim();
        if t.is_empty() {
            return None;
        }
        let within = indent(l) <= open;
        // (A case's label (`case 1:`) closes no block: what the case before declared is
        // in scope after it.)
        let label = (t.starts_with("case ") || t.starts_with("default")) && t.ends_with(':');
        if !label {
            open = open.min(indent(l));
        }
        if !within || declared_name(t)? != z {
            return None;
        }
        let head = t.strip_suffix(';')?;
        let head = head.split_once(" = ").map_or(head, |(h, _)| h);
        Some(bare(head.strip_suffix(z)?.strip_suffix(' ')?))
    });
    if local.is_some() {
        return local;
    }
    let (_, params) = lines.get(h)?.split_once('(')?;
    let (params, _) = params.rsplit_once(')')?;
    top_level_parts(params).into_iter().find_map(|p| {
        let p = p.split_once(" /*").map_or(p, |(v, _)| v).trim();
        let (ty, n) = p.rsplit_once(' ')?;
        (n == z).then(|| bare(ty))
    })
}

/// Type `ty` as declared, without the modifiers and annotations before it (`final`,
/// `@Nullable`, `@A(x = 1)`).
fn without_modifiers(ty: &str) -> &str {
    let mut t = ty.trim_start();
    for _ in steps(0..16) {
        if let Some(r) = t.strip_prefix("final ") {
            t = r.trim_start();
            continue;
        }
        let Some(r) = t.strip_prefix('@') else {
            break;
        };
        let name_end = r
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$' || c == '.'))
            .unwrap_or(r.len());
        let (_, mut rest) = r.split_at(name_end);
        if rest.starts_with('(') {
            let mut depth = 0i32;
            let mut end = None;
            for (k, c) in masked_literals(rest).char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(k + 1);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            rest = rest.get(end.unwrap_or(rest.len())..).unwrap_or_default();
        }
        t = rest.trim_start();
    }
    t
}

/// The class value `x` is certainly of, from the whole of it: an object made (`new C(..)`,
/// an array `new C[..]`, with nothing after) or a cast (`(C) y`, no operator after);
/// `None` for any other value (a call on what is made, an operation on what is cast).
fn made_of(x: &str) -> Option<&str> {
    if let Some(rest) = x.strip_prefix("new ") {
        let at = rest.find(['(', '['])?;
        let (class, args) = rest.split_at(at);
        if !is_type_name(class) || !brackets_only(args) {
            return None;
        }
        // An array's class with its brackets (`int[]`, `C[2][3]`), its values after left.
        return Some(if args.starts_with('[') {
            rest.split('{').next().unwrap_or(rest)
        } else {
            class
        });
    }
    let (class, operand) = x.strip_prefix('(')?.split_once(") ")?;
    // (`(C) -y` and `(C) +y` Java reads as `C` less or plus `y`, but of a primitive.)
    let primitive = numeric_rank(class).is_some() || class == "boolean";
    let signed = operand.starts_with(['-', '+']);
    (top_operators(x)?.is_empty() && is_type_name(class) && (primitive || !signed)).then_some(class)
}

/// Whether `t` is written as a type's name: a primitive one, or names joined by dots;
/// type arguments and array brackets after.
fn is_type_name(t: &str) -> bool {
    let base = t.split('<').next().unwrap_or(t).trim_end_matches("[]");
    let primitive = matches!(
        base,
        "int" | "long" | "short" | "byte" | "char" | "boolean" | "float" | "double"
    );
    primitive || (!base.is_empty() && base.split('.').all(is_name))
}

/// Whether `s` is bracketed groups only, one after another (`(a, b)`, `[2][3]`,
/// `[]{1, 2}`), nothing between or after them.
fn brackets_only(s: &str) -> bool {
    let Some(bare) = without_literals(s) else {
        return false;
    };
    let mut depth = 0i32;
    for c in bare.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ if depth == 0 => return false,
            _ => {}
        }
    }
    depth == 0 && !bare.is_empty()
}

/// `list` split at each `, ` outside type arguments (`<..>`) and brackets.
fn top_level_parts(list: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut from = 0;
    let bytes = list.as_bytes();
    for (k, c) in masked_literals(list).char_indices() {
        match c {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            ',' if depth == 0 && bytes.get(k + 1) == Some(&b' ') => {
                out.push(list.get(from..k).unwrap_or_default());
                from = k + 2;
            }
            _ => {}
        }
    }
    out.push(list.get(from..).unwrap_or_default());
    out
}

/// The choice `if (c) { z = a; break L; } z = b;` makes, for `z` of type `ty`, as code is
/// written (`!c ? b : a`: a compiler tests the negation to jump to the second value),
/// after the reference decompiler's `TernaryMod`; `None` where Java would give the
/// choice a type other than that each value takes as `z`'s, or a value is not a plain
/// one (a choice itself, an assignment, a lambda, a boolean constant).
///
/// Two values of a primitive type are promoted to a common one before `z` takes it,
/// which changes nothing (each is one `z` takes as it is) but for two: an `int` constant
/// of a `byte`, `short` or `char` (the choice an `int`, which `z` does not take: the
/// constant cast, as the reference decompiler writes it), and a `double` from an `int`
/// or `long` and a `float` (the choice a `float`, rounding: one value must be a
/// `double`). References are chosen as they are, but two boxed numbers of two types
/// (for `Object`, `Number`, `Serializable`, `Comparable` and the like) are unboxed and
/// promoted: one value must be no number (`null`, `this`, a string, an object or cast
/// of another class).
fn chosen(ty: &str, c: &str, a: &str, b: &str) -> Option<String> {
    let plain = |x: &str| {
        !x.contains(" ? ")
            && !x.contains("->")
            && !assigns(x)
            && !matches!(x, "true" | "false")
            && balanced(x)
            && top_operators(x).is_some()
    };
    if !plain(a) || !plain(b) || c.contains(" ? ") || !balanced(c) {
        return None;
    }
    const BOXED: [&str; 8] = [
        "Integer",
        "Long",
        "Short",
        "Byte",
        "Character",
        "Float",
        "Double",
        "Boolean",
    ];
    // A class's simple name, its type arguments left out.
    let simple = |t: &str| {
        let t = t.split('<').next().unwrap_or(t);
        t.rsplit('.').next().unwrap_or(t).to_string()
    };
    // A constant (its type known from its text) of another type than `to`, cast: of two
    // `byte`, `short` and `char` values not one type, Java makes an `int` but of a
    // constant that fits the other's type. (A value of no known type is one `z` takes as
    // it is: of `z`'s type, or `byte` for a `short`, which makes a `short`.)
    let cast = |x: &str, to: &str| match known_type(x) {
        Some(t) if t != to => format!("({to}) {x}"),
        _ => x.to_string(),
    };
    let (a, b) = match ty {
        "byte" | "short" | "char" => (cast(a, ty), cast(b, ty)),
        "double" => {
            let double = |x: &str| {
                known_type(x) == Some("double")
                    || (x.starts_with("(double) ")
                        && top_operators(x).is_some_and(|o| o.is_empty()))
            };
            if !double(a) && !double(b) {
                return None;
            }
            (a.to_string(), b.to_string())
        }
        "int" | "long" | "float" | "boolean" => (a.to_string(), b.to_string()),
        _ if ty.ends_with(']') => (a.to_string(), b.to_string()),
        _ => {
            let wide = matches!(
                simple(ty).as_str(),
                "Object" | "Number" | "Serializable" | "Comparable" | "Constable" | "ConstantDesc"
            );
            // Of a class other than a boxed number's, certainly.
            let other = |x: &str| {
                matches!(x, "null" | "this")
                    || without_literals(x).is_some_and(|w| w == "\"\"")
                    || made_of(x).is_some_and(|t| {
                        let n = simple(t);
                        let primitive = matches!(
                            n.as_str(),
                            "int"
                                | "long"
                                | "short"
                                | "byte"
                                | "char"
                                | "boolean"
                                | "float"
                                | "double"
                        );
                        is_name(&n) && !BOXED.contains(&n.as_str()) && !primitive
                            || t.ends_with(']')
                    })
            };
            if wide && !other(a) && !other(b) {
                return None;
            }
            // Of a boxed number's class, a value of the primitive type unboxes the other
            // (failing where it is `null`): one must be `null`, or each that class's.
            let name = simple(ty);
            let boxed = |x: &str| made_of(x).is_some_and(|t| simple(t) == name);
            if BOXED.contains(&name.as_str())
                && a != "null"
                && b != "null"
                && !(boxed(a) && boxed(b))
            {
                return None;
            }
            (a.to_string(), b.to_string())
        }
    };
    Some(format!("{} ? {b} : {a}", negated(c)))
}

/// Where [`fold_boolean`] looks on after joining two tests at line `k` (indented
/// `ind`): the line before it, or the block opening two blocks out, the earlier.
fn joined_from(lines: &[String], k: usize, ind: usize) -> usize {
    let h1 = holder(lines, k, ind);
    let i1 = lines
        .get(h1)
        .map_or(0, |l| l.len() - l.trim_start_matches(' ').len());
    let h2 = holder(lines, h1, i1);
    k.saturating_sub(1).min(h2)
}

/// Block `L: {` at line `k` of `lines` (indented `ind`) written `L: { M: { [comments]
/// if (c) break M; z = a; break L; } z = b; }` (`L`, `M` named only there): the
/// comments (outdented to `L`'s indent) and `z = c ? b : a;` as one line, the value
/// written as [`fold_boolean`] writes one; the block ends `comments + 7` lines past `k`.
fn chose_value(
    lines: &[String],
    k: usize,
    ind: usize,
    label: &str,
    count: &dyn Fn(&str) -> usize,
) -> Option<(Vec<String>, String)> {
    let at = |j: usize, extra: usize| -> Option<String> {
        let l = lines.get(j)?.trim_end_matches(['\n', '\r']);
        let i = l.len() - l.trim_start_matches(' ').len();
        (i == ind + extra).then(|| l.trim_start().to_string())
    };
    let inner = at(k + 1, 4)?;
    let inner = inner
        .strip_suffix(": {")
        .filter(|l| is_name(l) && count(l) == 2)?;
    let mut j = k + 2;
    let mut notes = Vec::new();
    for _ in steps(0..lines.len()) {
        let t = at(j, 8)?;
        if !t.starts_with("//") {
            break;
        }
        notes.push(format!("{}{t}\n", " ".repeat(ind)));
        j += 1;
    }
    let (c, jump) = jump_if(&at(j, 8)?).map(|(c, s)| (c.to_string(), s.to_string()))?;
    let assigned = |t: String| -> Option<(String, String)> {
        let (z, v) = t.strip_suffix(';')?.split_once(" = ")?;
        Some((z.to_string(), v.to_string()))
    };
    let (z, a) = assigned(at(j + 1, 8)?)?;
    let (z2, b) = assigned(at(j + 4, 4)?)?;
    let fits = jump == format!("break {inner};")
        && is_name(&z)
        && z == z2
        && at(j + 2, 8)? == format!("break {label};")
        && at(j + 3, 4)? == "}"
        && at(j + 5, 0)? == "}";
    if !fits {
        return None;
    }
    let c = bool_test(&c).unwrap_or(c);
    let value = match (b.as_str(), a.as_str()) {
        ("true", "false") => c,
        ("false", "true") => negated(&c),
        _ => chosen(&declared_type(lines, k, &z)?, &c, &b, &a)?,
    };
    Some((notes, format!("{}{z} = {value};\n", " ".repeat(ind))))
}

/// One fold of [`fold_booleans`] in `lines`, looking from line `from`; where to look on
/// from, `None` when none is left.
fn fold_boolean(lines: &mut Vec<String>, from: usize) -> Option<usize> {
    let joined = lines.concat();
    // Each round goes over all of the text: that is work as well (out of it, the method
    // keeps the text it had before the passes, as for any pass).
    if !spend_text(&joined) {
        return None;
    }
    let mut uses: HashMap<&str, usize> = HashMap::new();
    for (_, w, member) in identifiers(&joined) {
        if !member {
            *uses.entry(w).or_default() += 1;
        }
    }
    let count = |w: &str| uses.get(w).copied().unwrap_or(0);
    let indent = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let body = |l: &str| l.trim_end_matches(['\n', '\r']).to_string();
    for k in steps(from..lines.len()) {
        let Some(line) = lines.get(k).map(|l| body(l)) else {
            continue;
        };
        let ind = indent(&line);
        let pad = " ".repeat(ind);
        let text = line.trim_start();
        // `x ^ true` (a boolean flipped) as `!x`: `x` all that `^` takes on its left.
        if let Some(head) = text.strip_suffix(" ^ true;") {
            let (to, x) = match head.strip_prefix("return ") {
                Some(x) => ("return ".to_string(), x),
                None => match head.split_once(" = ") {
                    Some((z, x)) if is_name(z) => (format!("{z} = "), x),
                    _ => ("".to_string(), ""),
                },
            };
            if !to.is_empty()
                && balanced(x)
                && let Some(ops) = top_operators(x)
                && ops.iter().all(|o| binds(o).is_some_and(|b| b >= 6))
            {
                let n = if ops.is_empty() {
                    format!("!{x}")
                } else {
                    format!("!({x})")
                };
                if let Some(slot) = lines.get_mut(k) {
                    *slot = format!("{pad}{to}{n};\n");
                }
                return Some(k);
            }
        }
        // A boolean tested against `true` or `false`: the boolean (a loop's label kept).
        let (named, unnamed) = match text.split_once(": ") {
            Some((l, rest)) if is_name(l) && rest.starts_with("while (") => {
                (text.get(..l.len() + 2).unwrap_or(""), rest)
            }
            _ => ("", text),
        };
        if let Some((head, c)) = test_head(unnamed)
            && let Some(b) = bool_test(c)
        {
            if let Some(slot) = lines.get_mut(k) {
                *slot = format!("{pad}{named}{head}{b}) {{\n");
            }
            return Some(k);
        }
        // The same in an `if` with no braces whose statement is a jump.
        if let Some((c, jump)) = jump_if(text)
            && let Some(b) = bool_test(c)
        {
            if let Some(slot) = lines.get_mut(k) {
                *slot = format!("{pad}if ({b}) {jump}\n");
            }
            return Some(k);
        }
        // `if (a) jump; if (b) jump;` (the same jump): `if (a || b) jump;`, as the second
        // test is looked at only where the first fails.
        if let Some((a, jump)) = jump_if(text)
            && let Some(next) = lines.get(k + 1).map(|l| body(l))
            && indent(&next) == ind
            && let Some((b, jump2)) = jump_if(next.trim_start())
            && jump == jump2
        {
            let b = bool_test(b).unwrap_or_else(|| b.to_string());
            let joined = format!("{pad}if ({} || {}) {jump}\n", or_operand(a), or_operand(&b));
            lines.splice(k..=k + 1, [joined]);
            // One just before, of the same jump, joins this one next; the two blocks
            // holding it may now choose a value (see [`chose_value`]).
            return Some(joined_from(lines, k, ind));
        }
        // `if (a) { if (b) jump; }` (nothing else in the first, no `else` to it):
        // `if (a && b) jump;`.
        if let Some(("if (", a)) = test_head(text)
            && let Some(next) = lines.get(k + 1).map(|l| body(l))
            && indent(&next) == ind + 4
            && let Some((b, jump)) = jump_if(next.trim_start())
            && lines
                .get(k + 2)
                .is_some_and(|l| body(l) == format!("{pad}}}"))
        {
            let b = bool_test(b).unwrap_or_else(|| b.to_string());
            let joined = format!(
                "{pad}if ({} && {}) {jump}\n",
                and_operand(a),
                and_operand(&b)
            );
            lines.splice(k..=k + 2, [joined]);
            // One just before, of the same jump, joins this one next; the two blocks
            // holding it may now choose a value (see [`chose_value`]).
            return Some(joined_from(lines, k, ind));
        }
        // `L: { M: { if (c) break M; z = a; break L; } z = b; }` (`a`, `b` the two
        // booleans; comments ahead of the test): `z = c ? b : a`, as the test chooses.
        if let Some(label) = text.strip_suffix(": {").filter(|l| is_name(l))
            && count(label) == 2
            && let Some(f) = chose_value(lines.as_slice(), k, ind, label, &count)
        {
            let (notes, value_at) = f;
            let mut new = notes;
            new.push(value_at);
            let end = k + new.len() + 6;
            lines.splice(k..=end, new);
            return Some(holder(lines, k, ind));
        }
        // `if (a) { if (b) { .. } }`: one test, both holding (nothing else in the first,
        // no `else` to either).
        if let Some((head @ ("if (" | "} else if ("), a)) = test_head(text)
            && let Some(next) = lines.get(k + 1).map(|l| body(l))
            && indent(&next) == ind + 4
            && let Some(("if (", b)) = test_head(next.trim_start())
        {
            let inner_close = format!("{pad}    }}");
            let close = format!("{pad}}}");
            let Some(ic) = (k + 2..lines.len())
                .steps()
                .find(|&j| lines.get(j).is_some_and(|l| body(l) == inner_close))
            else {
                continue;
            };
            let inside = (k + 2..ic)
                .map(|j| lines.get(j).map(|l| body(l)))
                .collect::<Option<Vec<_>>>();
            if let Some(inside) = inside
                && inside.iter().all(|l| l.is_empty() || indent(l) >= ind + 8)
                && lines.get(ic + 1).is_some_and(|l| body(l) == close)
            {
                let mut new = vec![format!(
                    "{pad}{head}{} && {}) {{\n",
                    // The second test against a constant as the boolean, as its line
                    // would have become (the first line's was, just before).
                    and_operand(a),
                    and_operand(&bool_test(b).unwrap_or_else(|| b.to_string()))
                )];
                new.extend(
                    inside
                        .iter()
                        .map(|l| format!("{}\n", l.get(4..).unwrap_or(""))),
                );
                new.push(format!("{close}\n"));
                lines.splice(k..=ic + 1, new);
                // Looked at from the outermost `if` down, one holding this one was looked
                // at before and folds the same either way: on from this one.
                return Some(k);
            }
        }
        // `L: { .. if (c) { z = a; break L; } z = b; }` (`a`, `b` the two booleans).
        if let Some(label) = text.strip_suffix(": {").filter(|l| is_name(l))
            && count(label) == 2
        {
            let close = format!("{pad}}}");
            let Some(end) = (k + 1..lines.len())
                .steps()
                .find(|&j| lines.get(j).is_some_and(|l| body(l) == close))
            else {
                continue;
            };
            let Some(tail) = end.checked_sub(5).filter(|&t| t > k) else {
                continue;
            };
            let inner = |j: usize, extra: usize| -> Option<String> {
                let l = body(lines.get(j)?);
                (indent(&l) == ind + extra).then(|| l.trim_start().to_string())
            };
            let folded = (|| {
                let c = inner(tail, 4)?
                    .strip_prefix("if (")?
                    .strip_suffix(") {")?
                    .to_string();
                let (z, a) = inner(tail + 1, 8)?
                    .strip_suffix(';')?
                    .split_once(" = ")
                    .map(|(z, a)| (z.to_string(), a.to_string()))?;
                let (z2, b) = inner(tail + 4, 4)?
                    .strip_suffix(';')?
                    .split_once(" = ")
                    .map(|(z, b)| (z.to_string(), b.to_string()))?;
                let fits = balanced(&c)
                    && is_name(&z)
                    && z == z2
                    && inner(tail + 2, 8)? == format!("break {label};")
                    && inner(tail + 3, 4)? == "}";
                // A test against a constant as the boolean, as an `if` has it.
                let c = bool_test(&c).unwrap_or(c);
                let value = match (a.as_str(), b.as_str()) {
                    ("true", "false") => c,
                    ("false", "true") => negated(&c),
                    // Two values of another kind: the choice, where Java gives it the
                    // variable's type.
                    _ => chosen(&declared_type(lines.as_slice(), k, &z)?, &c, &a, &b)?,
                };
                fits.then(|| format!("{pad}{z} = {value};\n"))
            })();
            // What comes before the test, in the block or not, is the same code: none
            // of it declares a name of the block (it would reach on past it).
            let Some(f) = folded else {
                continue;
            };
            let before = (k + 1..tail)
                .map(|j| lines.get(j).map(|l| body(l)))
                .collect::<Option<Vec<_>>>();
            if let Some(before) = before
                && before.iter().all(|l| {
                    l.is_empty()
                        || indent(l) > ind + 4
                        || indent(l) == ind + 4 && !declares(l.trim_start())
                })
            {
                let mut new: Vec<String> = before
                    .iter()
                    .map(|l| format!("{}\n", l.get(4..).unwrap_or("")))
                    .collect();
                new.push(f);
                lines.splice(k..=end, new);
                // The block holding it (it may now end as one to fold) is looked at again.
                return Some(holder(lines, k, ind));
            }
        }
        // `z = e;` then `return z;`, with `z` a boolean used nowhere else.
        if let Some((z, e)) = text.strip_suffix(';').and_then(|t| t.split_once(" = "))
            && is_name(z)
            && count(z) == 3
            && lines
                .get(k + 1)
                .is_some_and(|l| body(l) == format!("{pad}return {z};"))
            && let Some(decl) = lines
                .iter()
                .position(|l| l.trim() == format!("boolean {z};"))
                // Declared before (the lines after it move up as it goes).
                .filter(|&d| d < k)
        {
            let ret = format!("{pad}return {e};\n");
            if let Some(slot) = lines.get_mut(k) {
                *slot = ret;
            }
            lines.remove(k + 1);
            lines.remove(decl);
            return Some(k.saturating_sub(1));
        }
    }
    None
}

/// [`renamed_keeping`] alone.
#[cfg(test)]
fn rename_vars(text: &str, renames: &[(String, String)]) -> String {
    renamed_keeping(text, renames, &HashSet::new()).0
}

/// Method text `text` (its header and body) with its variables named as `renames`
/// says (old name, wanted name), each made unique, in the order they first appear,
/// among the names the text uses otherwise (not members, nor names called) and the
/// ones given before; and the names the variables named `of` (old names) end up with.
pub fn renamed_keeping(
    text: &str,
    renames: &[(String, String)],
    of: &HashSet<String>,
) -> (String, HashSet<String>) {
    if renames.is_empty() {
        return (text.to_string(), of.clone());
    }
    let ids = identifiers(text);
    let old: HashMap<&str, &str> = renames
        .iter()
        .map(|(o, n)| (o.as_str(), n.as_str()))
        .collect();
    let called = |i: usize, w: &str| {
        text.get(i + w.len()..)
            .is_some_and(|r| r.trim_start().starts_with('('))
    };
    let mut taken: HashSet<String> = ids
        .iter()
        .filter(|&&(i, w, member)| !member && !old.contains_key(w) && !called(i, w))
        .map(|(_, w, _)| w.to_string())
        .collect();
    let mut tried = HashMap::new();
    let mut map: HashMap<&str, String> = HashMap::new();
    for &(_, w, member) in &ids {
        if member || map.contains_key(w) {
            continue;
        }
        if let Some(&n) = old.get(w) {
            let u = unique_name(n, &mut taken, &mut tried);
            map.insert(w, u);
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut k = 0;
    for (i, w, member) in ids {
        let Some(n) = (!member).then(|| map.get(w)).flatten() else {
            continue;
        };
        if let Some(h) = text.get(k..i) {
            out.push_str(h);
        }
        out.push_str(n);
        k = i + w.len();
    }
    if let Some(t) = text.get(k..) {
        out.push_str(t);
    }
    // Those renamed, by their new names; the others keep theirs.
    let kept = of
        .iter()
        .map(|o| map.get(o.as_str()).unwrap_or(o).clone())
        .collect();
    (out, kept)
}

/// The items of a `fill-array-data` payload as literals of element type `elem`; `None`
/// if the type has another width or a value it cannot hold.
fn array_items(ctx: &Ctx, elem: &str, width: u16, data: &[u8]) -> Option<String> {
    let w = match elem {
        "boolean" | "byte" => 1,
        "short" | "char" => 2,
        "int" | "float" => 4,
        "long" | "double" => 8,
        _ => return None,
    };
    if usize::from(width) != w || !data.len().is_multiple_of(w) {
        return None;
    }
    let mut out = String::new();
    for (k, chunk) in data.chunks(w).enumerate() {
        if k > 0 {
            out.push_str(", ");
        }
        let x = chunk.iter().rev().fold(0u64, |a, &b| (a << 8) | b as u64);
        match elem {
            "boolean" => out.push_str(match x {
                0 => "false",
                1 => "true",
                _ => return None,
            }),
            "byte" => {
                let _ = write!(out, "{}", x as u8 as i8);
            }
            "short" => {
                let _ = write!(out, "{}", x as u16 as i16);
            }
            "char" => super::escape_char(&mut out, x as u16),
            "int" => out.push_str(&int_literal(ctx, x as u32 as i32)),
            "float" => {
                let f = f32::from_bits(x as u32);
                if f.is_nan() && x as u32 != f32::NAN.to_bits() {
                    let _ = write!(out, "java.lang.Float.intBitsToFloat({:#x})", x as u32);
                } else {
                    super::float_lit(&mut out, f64::from(f), true);
                }
            }
            "long" => {
                let _ = write!(out, "{}L", x as i64);
            }
            _ => {
                let f = f64::from_bits(x);
                if f.is_nan() && x != f64::NAN.to_bits() {
                    let _ = write!(out, "java.lang.Double.longBitsToDouble({x:#x}L)");
                } else {
                    super::float_lit(&mut out, f, false);
                }
            }
        }
    }
    Some(out)
}

/// A body split before and after its first statement when that is a one-line
/// `super(...)` or `this(...)` call: the text up to and with the call, right in the
/// body, and the rest. Comments and blank lines may come before it; so may openings of
/// labeled blocks (`L0010: {`, each one level deeper), out of which the call is taken:
/// nothing runs between their opening and it, and only breaks leave them.
fn ctor_call_split(text: &str) -> Option<(String, String)> {
    let mut at = 0;
    let mut labels_at = None;
    let mut depth = 0;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let t = line.trim();
        // A comment of its own line (`/* */` holding no other end).
        let block_comment = t.starts_with("/*")
            && t.ends_with("*/")
            && t.find("*/").is_some_and(|e| e + 2 == t.len());
        if t.is_empty() || t.starts_with("//") || block_comment {
            continue;
        }
        let indent = 8 + 4 * depth;
        let body = line
            .get(indent..)
            .filter(|_| {
                line.get(..indent)
                    .is_some_and(|s| s.bytes().all(|b| b == b' '))
            })
            .filter(|l| !l.starts_with(' '))?;
        if is_label_open(t) {
            labels_at.get_or_insert(start);
            depth += 1;
            continue;
        }
        // The statement without a comment after it.
        let code = match t.find(" /* ") {
            Some(i) if t.ends_with("*/") => t.get(..i).unwrap_or(t),
            _ => t,
        };
        if !((body.starts_with("super(") || body.starts_with("this(")) && code.ends_with(");")) {
            return None;
        }
        return Some(match labels_at {
            None => (text.get(..at)?.to_string(), text.get(at..)?.to_string()),
            Some(l) => (
                format!("{}        {t}\n", text.get(..l)?),
                format!("{}{}", text.get(l..start)?, text.get(at..)?),
            ),
        });
    }
    None
}

/// Whether `name` is a variable the typed pass names (`r<register>[_<n>]`).
pub(super) fn is_temp(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('r') else {
        return false;
    };
    let (reg, n) = match rest.split_once('_') {
        Some((a, b)) => (a, Some(b)),
        None => (rest, None),
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    digits(reg) && n.is_none_or(digits)
}

/// Byte offsets in `text` of variable `name` read as a whole word (not a member
/// `x.name`, nor inside a string or character literal; a name in a comment counts).
fn reads_of(text: &str, name: &str) -> Vec<usize> {
    if !spend_text(text) {
        return Vec::new();
    }
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let mut quoted = vec![false; text.len() + 1];
    let mut q: Option<char> = None;
    let mut escaped = false;
    // In a `//` comment (to the line's end) or a `/* */` one: quotes there open nothing.
    let mut line_comment = false;
    let mut block_comment = false;
    let mut prev = '\0';
    for (i, c) in text.char_indices() {
        let next = text.get(i + c.len_utf8()..).and_then(|t| t.chars().next());
        if c == '\n' {
            q = None;
            escaped = false;
            line_comment = false;
            prev = c;
            continue;
        }
        if line_comment {
            continue;
        }
        if block_comment {
            if prev == '*' && c == '/' {
                block_comment = false;
                prev = '\0';
            } else {
                prev = c;
            }
            continue;
        }
        if q.is_none() && c == '/' && next == Some('/') {
            line_comment = true;
            continue;
        }
        if q.is_none() && c == '/' && next == Some('*') {
            block_comment = true;
            prev = '\0';
            continue;
        }
        if let Some(open) = q {
            if let Some(slot) = quoted.get_mut(i) {
                *slot = true;
            }
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == open {
                q = None;
            }
        } else if c == '"' || c == '\'' {
            q = Some(c);
            if let Some(slot) = quoted.get_mut(i) {
                *slot = true;
            }
        }
    }
    text.match_indices(name)
        .map(|(at, _)| at)
        .filter(|&at| {
            let before = text.get(..at).and_then(|t| t.chars().next_back());
            let after = text.get(at + name.len()..).and_then(|t| t.chars().next());
            !before.is_some_and(|c| word(c) || c == '.')
                && !after.is_some_and(word)
                && !quoted.get(at).copied().unwrap_or(true)
        })
        .collect()
}

/// Whether the start `pre` of an expression, up to a value read in it, computes nothing
/// before that value that could see or change what its computation does. Allowed: local
/// variables and literals; calls opened and not closed (`f(`, `v.f(`, `super(`, `this(`,
/// `v.super(`: Java runs a call after its arguments); casts, unary and binary operators
/// (applied after their operands); brackets. Not: a call made (closed), a field read,
/// an array element, `new` (it may initialize a class), `++`/`--`/`=`, or a condition
/// (`?:`, `&&`, `||`: the value would be computed only sometimes).
fn inert_before(pre: &str, is_class: &dyn Fn(&str) -> bool) -> bool {
    let local = |w: &str| {
        w == "this"
            || is_temp(w)
            || w.strip_prefix('v')
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
    };
    let word_char = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let chars: Vec<char> = pre.chars().collect();
    let at = |i: usize| chars.get(i).copied();
    // Open brackets: true for a call's.
    let mut open: Vec<bool> = Vec::new();
    // Depths of casts and operators that may throw (`/`, `%`) not applied yet: their
    // operand must not end before the value. The text this reads never has a string `+`
    // (concatenation is written as the calls the code makes) nor unboxing an operator
    // does by itself (written as its call), so other operators compute nothing to see.
    let mut pending: Vec<usize> = Vec::new();
    // An operand ending at depth `d` applies what is pending there or deeper.
    let ends = |pending: &[usize], d: usize| pending.iter().any(|&t| t >= d);
    let mut i = 0;
    while let Some(c) = at(i) {
        match c {
            ' ' => i += 1,
            ',' => {
                if ends(&pending, open.len()) {
                    return false;
                }
                i += 1;
            }
            '"' | '\'' => {
                if ends(&pending, open.len()) {
                    return false;
                }
                // A literal without escapes.
                let close = chars
                    .get(i + 1..)
                    .and_then(|r| r.iter().position(|&x| x == c || x == '\\'));
                match close {
                    Some(n) if at(i + 1 + n) == Some(c) => i += n + 2,
                    _ => return false,
                }
            }
            '(' => {
                // A cast: a type name alone in brackets, then a space.
                let name_end = (i + 1..chars.len()).steps().find(|&k| {
                    !at(k).is_some_and(|x| word_char(x) || x == '.' || x == '[' || x == ']')
                });
                let cast = name_end.is_some_and(|e| {
                    e > i + 1
                        && at(e) == Some(')')
                        && at(e + 1) == Some(' ')
                        && chars.get(i + 1..e).is_some_and(|n| {
                            // A primitive or a known class (not a field in brackets).
                            let name: String = n.iter().collect();
                            let base = name.trim_end_matches("[]");
                            matches!(
                                base,
                                "boolean"
                                    | "byte"
                                    | "char"
                                    | "short"
                                    | "int"
                                    | "long"
                                    | "float"
                                    | "double"
                            ) || is_class(base)
                        })
                });
                match name_end {
                    Some(e) if cast => {
                        // `null` cast (to pick an overload) throws nothing.
                        let null = chars
                            .get(e + 2..e + 6)
                            .is_some_and(|w| w == ['n', 'u', 'l', 'l'])
                            && !at(e + 6).is_some_and(word_char);
                        if !null {
                            pending.push(open.len());
                        }
                        i = e + 1;
                    }
                    _ => {
                        open.push(false);
                        i += 1;
                    }
                }
            }
            ')' => {
                if open.pop() != Some(false) || ends(&pending, open.len()) {
                    return false;
                }
                i += 1;
            }
            '+' | '-' if at(i + 1) == Some(c) => return false,
            '&' | '|' if at(i + 1) == Some(c) => return false,
            '=' => {
                let prev = i.checked_sub(1).and_then(at);
                // A comparison (`==`, `!=`, `<=`, `>=`), not an assignment (`>>=`, `<<=`).
                let shift =
                    matches!(prev, Some('<' | '>')) && i.checked_sub(2).and_then(at) == prev;
                if shift || !(at(i + 1) == Some('=') || matches!(prev, Some('=' | '!' | '<' | '>')))
                {
                    return false;
                }
                i += 1;
            }
            '/' if at(i + 1) == Some('*') => {
                // A comment (`/* 0x10 */`): nothing computed.
                let close = (i + 2..chars.len())
                    .steps()
                    .find(|&k| at(k) == Some('*') && at(k + 1) == Some('/'));
                match close {
                    Some(k) => i = k + 2,
                    None => return false,
                }
            }
            '/' | '%' => {
                pending.push(open.len());
                i += 1;
            }
            '+' | '-' | '*' | '<' | '>' | '!' | '~' | '&' | '|' | '^' => i += 1,
            c if word_char(c) => {
                let start = i;
                while at(i).is_some_and(|x| word_char(x) || x == '.') {
                    i += 1;
                }
                let w: String = chars.get(start..i).unwrap_or_default().iter().collect();
                if w == "new" {
                    // A constructor call opened: Java runs it after its arguments (the
                    // class is initialized before them, as `new A(new B())` compiles).
                    while at(i) == Some(' ') {
                        i += 1;
                    }
                    let ty = i;
                    while at(i).is_some_and(|x| word_char(x) || x == '.') {
                        i += 1;
                    }
                    if i == ty || at(i) != Some('(') || ends(&pending, open.len()) {
                        return false;
                    }
                    open.push(true);
                    i += 1;
                    continue;
                }
                if w == "instanceof" {
                    return false;
                }
                let parts: Vec<&str> = w.split('.').collect();
                if at(i) != Some('(') && ends(&pending, open.len()) {
                    return false;
                }
                // A number (`1.5f`) is a literal.
                if w.starts_with(|d: char| d.is_ascii_digit()) {
                    continue;
                }
                if at(i) == Some('(') {
                    // A method of a local, or a static one of a class (not of a field).
                    let ok = match parts.as_slice() {
                        [_] => true,
                        [recv, _] if local(recv) => true,
                        [.., _] => w.rsplit_once('.').is_some_and(|(cls, _)| is_class(cls)),
                        [] => false,
                    };
                    if !ok {
                        return false;
                    }
                    open.push(true);
                    i += 1;
                } else if parts.len() != 1 {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

/// Whether expression `e` has a space outside brackets and literals (it is not one
/// operand by itself).
fn spaced(e: &str) -> bool {
    let mut depth = 0i32;
    let mut q: Option<char> = None;
    let mut escaped = false;
    for c in e.chars() {
        if let Some(open) = q {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == open {
                q = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => q = Some(c),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ' ' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

/// Most statements before a constructor's call [`inline_ctor_prefix`] writes in it.
const PREFIX_DEFS: usize = 256;

/// A constructor body whose statements before its first `super(...)` or `this(...)`
/// (comments aside, each a line of its own right in the body) only set variables
/// (`rN = e;`), each read once after, by a later one of them or the call and by nothing
/// past the call: each value written where it is read, so that the call comes first
/// (its arguments may be computed). Only when that keeps the order the values were
/// computed in (a literal or a name alone may move), and no value is computed under a
/// condition (`?:`, `&&`, `||`). The new body and the variables gone; None otherwise.
fn inline_ctor_prefix(
    body: &str,
    is_class: &dyn Fn(&str) -> bool,
) -> Option<(String, Vec<String>)> {
    struct Def {
        name: String,
        expr: String,
    }
    let mut defs: Vec<Def> = Vec::new();
    let mut kept = String::new();
    let mut at = 0;
    let mut call: Option<(String, usize)> = None;
    for line in body.split_inclusive('\n') {
        at += line.len();
        let t = line.trim();
        let block_comment = t.starts_with("/*")
            && t.ends_with("*/")
            && t.find("*/").is_some_and(|e| e + 2 == t.len());
        if t.is_empty() || t.starts_with("//") || block_comment {
            kept.push_str(line);
            continue;
        }
        let code = line
            .strip_prefix("        ")
            .filter(|l| !l.starts_with(' '))?;
        let code = code.trim_end();
        let head = code.split('(').next().unwrap_or("");
        if head == "super" || head == "this" || head.ends_with(".super") {
            if !code.ends_with(");") {
                return None;
            }
            call = Some((code.to_string(), at));
            break;
        }
        let (name, expr) = code.split_once(" = ")?;
        let expr = expr.strip_suffix(';')?;
        if !is_temp(name)
            || !reads_of(expr, name).is_empty()
            || expr.contains(" ? ")
            || expr.contains("&&")
            || expr.contains("||")
            || expr.contains("->")
        {
            return None;
        }
        // (Each is looked at against each other: so many at most.)
        if defs.len() >= PREFIX_DEFS {
            return None;
        }
        defs.push(Def {
            name: name.to_string(),
            expr: expr.to_string(),
        });
    }
    let (mut call_text, end) = call?;
    if defs.is_empty() || call_text.contains("->") {
        return None;
    }
    let rest = body.get(end..)?;
    // Each variable set once, and not read by a statement before the one setting it.
    for (k, d) in defs.iter().enumerate() {
        if defs
            .iter()
            .take(k)
            .any(|e| e.name == d.name || !reads_of(&e.expr, &d.name).is_empty())
        {
            return None;
        }
    }
    // A copy of `this` or of a name, read nowhere: left out (it does nothing, and Java
    // does not let `this` be read before the call).
    let dead: Vec<bool> = defs
        .iter()
        .enumerate()
        .map(|(k, d)| {
            // `this` among them.
            let copy = d
                .expr
                .starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && d.expr
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
            copy && reads_of(rest, &d.name).is_empty()
                && reads_of(&call_text, &d.name).is_empty()
                && defs
                    .iter()
                    .skip(k + 1)
                    .all(|e| reads_of(&e.expr, &d.name).is_empty())
        })
        .collect();
    let mut gone_copies: Vec<String> = Vec::new();
    let mut live: Vec<Def> = Vec::new();
    for (d, is_dead) in defs.into_iter().zip(dead) {
        if is_dead {
            gone_copies.push(d.name);
        } else {
            live.push(d);
        }
    }
    let defs = live;
    if defs.is_empty() {
        return Some((format!("{kept}        {call_text}\n{rest}"), gone_copies));
    }
    // Each variable read once, by a later statement or the call; none past the call.
    let mut reader: Vec<usize> = Vec::new();
    for (k, d) in defs.iter().enumerate() {
        if !reads_of(rest, &d.name).is_empty() {
            return None;
        }
        let mut found = None;
        let mut n = 0;
        for (j, later) in defs.iter().enumerate().skip(k + 1) {
            let r = reads_of(&later.expr, &d.name).len();
            n += r;
            if r > 0 {
                found = Some(j);
            }
        }
        let r = reads_of(&call_text, &d.name).len();
        n += r;
        if r > 0 {
            found = Some(defs.len());
        }
        if n != 1 {
            return None;
        }
        reader.push(found?);
    }
    // The order the values are computed in once written in place: a reader computes
    // what it reads (left to right) before itself.
    let pure = |e: &str| {
        let name = |t: &str| {
            !t.is_empty()
                && t.chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '$' || c == '.')
        };
        // A number, a class literal, an array made of a literal size (nothing to throw,
        // no class initialized).
        let number = |t: &str| t.starts_with(|d: char| d.is_ascii_digit()) && name(t);
        let array = |t: &str| {
            t.strip_prefix("new ")
                .and_then(|r| r.split_once('['))
                .is_some_and(|(ty, rest)| {
                    name(ty)
                        && rest.split_once(']').is_some_and(|(n, more)| {
                            !n.is_empty()
                                && n.bytes().all(|b| b.is_ascii_digit())
                                && more.split("[]").all(str::is_empty)
                        })
                })
        };
        number(e.strip_prefix('-').unwrap_or(e))
            || e.strip_suffix(".class").is_some_and(name)
            || array(e)
            || e.chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
            || e.strip_prefix('-')
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
            || (e.len() >= 2
                && e.starts_with('"')
                && e.ends_with('"')
                && !e
                    .get(1..e.len() - 1)
                    .is_some_and(|m| m.contains(['"', '\\'])))
    };
    // (So deep at most, in so many steps: none past them.)
    const ORDER_DEPTH: usize = 64;
    const ORDER_STEPS: usize = 1 << 12;
    fn order(
        node: usize,
        defs: &[(String, String, bool)],
        call: &str,
        seq: &mut Vec<usize>,
        depth: usize,
        steps: &mut usize,
    ) -> Option<()> {
        *steps += 1;
        if depth > defs.len().min(ORDER_DEPTH) || *steps > ORDER_STEPS {
            return None;
        }
        let text = match defs.get(node) {
            Some((_, e, _)) => e.as_str(),
            None => call,
        };
        let mut reads: Vec<(usize, usize)> = defs
            .iter()
            .enumerate()
            .take(node.min(defs.len()))
            .flat_map(|(k, (n, _, _))| reads_of(text, n).into_iter().map(move |p| (p, k)))
            .collect();
        reads.sort_unstable();
        for (_, k) in reads {
            order(k, defs, call, seq, depth + 1, steps)?;
            if defs.get(k).is_some_and(|d| !d.2) {
                seq.push(k);
            }
        }
        Some(())
    }
    let flat: Vec<(String, String, bool)> = defs
        .iter()
        .map(|d| (d.name.clone(), d.expr.clone(), pure(&d.expr)))
        .collect();
    let mut seq = Vec::new();
    order(defs.len(), &flat, &call_text, &mut seq, 0, &mut 0)?;
    let effects: Vec<usize> = (0..defs.len())
        .filter(|&k| !flat.get(k).is_some_and(|d| d.2))
        .collect();
    if seq != effects {
        return None;
    }
    // Nothing a reader computes before where a value goes in may come after it now
    // (another value aside, whose order is seen to above).
    for (k, d) in flat.iter().enumerate() {
        if d.2 {
            continue;
        }
        let j = reader.get(k).copied()?;
        let text = match flat.get(j) {
            Some((_, e, _)) => e.as_str(),
            None => call_text.as_str(),
        };
        let p = *reads_of(text, &d.0).first()?;
        if !inert_before(text.get(..p)?, is_class) {
            return None;
        }
    }
    // Written in place, first first (a value read by a later statement goes into it
    // before that is written into its own reader).
    let mut exprs: Vec<String> = defs.iter().map(|d| d.expr.clone()).collect();
    for k in steps(0..defs.len()) {
        let (name, e) = (defs.get(k)?.name.clone(), exprs.get(k)?.clone());
        let target = match reader.get(k).copied()? {
            j if j == defs.len() => &mut call_text,
            j => exprs.get_mut(j)?,
        };
        let p = *reads_of(target, &name).first()?;
        let before = target.get(..p)?.trim_end().chars().next_back();
        let after = target.get(p + name.len()..)?.trim_start().chars().next();
        let whole = matches!(before, Some('(' | ',')) && matches!(after, Some(')' | ','));
        let unary = e.starts_with(['-', '+', '!', '~']);
        let text = if (spaced(&e) || unary) && !whole {
            format!("({e})")
        } else {
            e
        };
        target.replace_range(p..p + name.len(), &text);
    }
    let mut gone: Vec<String> = defs.into_iter().map(|d| d.name).collect();
    gone.extend(gone_copies);
    Some((format!("{kept}        {call_text}\n{rest}"), gone))
}

/// How many of `lines` set `name`: `name = `, `name += ` and the like, `name++`,
/// `--name`.
fn sets_of(lines: &[&str], name: &str) -> usize {
    lines
        .iter()
        .filter(|l| {
            let t = l.trim_start();
            let after = |r: &str| {
                r.starts_with("++")
                    || r.starts_with("--")
                    || r.strip_prefix(' ').is_some_and(|r| {
                        let op = r.split(' ').next().unwrap_or("");
                        op.ends_with('=') && !matches!(op, "==" | "!=" | "<=" | ">=")
                    })
            };
            t.strip_prefix(name).is_some_and(after)
                || t.strip_prefix("++")
                    .or_else(|| t.strip_prefix("--"))
                    .is_some_and(|r| {
                        r.strip_prefix(name).is_some_and(|r| {
                            !r.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '$')
                        })
                    })
        })
        .count()
}

/// Whether a static method of class `class_raw` may be called `name`: no method of the
/// class or of its supertypes is, nor one of `helpers` (those it gets).
fn helper_free(
    ctx: &Ctx,
    class_raw: &str,
    helpers: &std::cell::RefCell<Vec<String>>,
    name: &str,
) -> bool {
    let call = format!(" {name}(");
    !ctx.hierarchy.has_method_named_up(class_raw, name)
        && !helpers.borrow().iter().any(|h| h.contains(&call))
}

/// What [`throw_only`] finds: the body's comments and blank lines, the expression
/// thrown, and the parameters it names, as arguments and as declared.
struct ThrowOnly {
    kept: String,
    thrown: String,
    args: Vec<String>,
    params: Vec<String>,
}

/// A constructor body (no constructor called) that is one statement, `throw e;`, `e`
/// naming no parameter among `params` but those the header declares (`names`, of types
/// `types`, none naming a type variable: a static method writes them), nor `this`, nor
/// `T` (the type variable of the method it goes to, see [`throwing_args`]).
fn throw_only(
    body: &str,
    params: &[String],
    names: &[String],
    types: &[String],
) -> Option<ThrowOnly> {
    let mut kept = String::new();
    let mut thrown = None;
    for line in body.split_inclusive('\n') {
        let t = line.trim();
        let block_comment = t.starts_with("/*")
            && t.ends_with("*/")
            && t.find("*/").is_some_and(|e| e + 2 == t.len());
        if t.is_empty() || t.starts_with("//") || block_comment {
            kept.push_str(line);
            continue;
        }
        let e = line
            .strip_prefix("        throw ")
            .and_then(|r| r.trim_end().strip_suffix(';'))
            .filter(|_| thrown.is_none())?;
        thrown = Some(e.to_string());
    }
    let thrown = thrown?;
    let named = |n: &str| mentions(&thrown, n);
    if named("this") || named("T") || params.iter().any(|p| named(p) && !names.contains(p)) {
        return None;
    }
    let mut args = Vec::new();
    let mut declared = Vec::new();
    for (n, t) in names.iter().zip(types) {
        if named(n) {
            args.push(n.clone());
            declared.push(format!("{} {n}", static_type(t)?));
        }
    }
    Some(ThrowOnly {
        kept,
        thrown,
        args,
        params: declared,
    })
}

/// The arguments of a call of constructor `key` (`<init>(params)`, raw) whose first is a
/// call of static method `name` (generic, its type inferred: see [`throw_only`]) with
/// arguments `pass`, which throws, the others never computed: each a default value of
/// its type. None without parameters.
fn throwing_args(key: &str, name: &str, pass: &str) -> Option<String> {
    let inner = key.strip_prefix("<init>(")?.strip_suffix(')')?;
    if inner.is_empty() {
        return None;
    }
    let mut args = vec![format!("{name}({pass})")];
    for t in inner.split(',').skip(1) {
        args.push(
            match t {
                "boolean" => "false",
                "char" => "'\\0'",
                "byte" => "(byte) 0",
                "short" => "(short) 0",
                "int" => "0",
                "long" => "0L",
                "float" => "0.0f",
                "double" => "0.0",
                _ => "null",
            }
            .to_string(),
        );
    }
    Some(args.join(", "))
}

/// What [`prologue_call`] makes: the body, the variables gone, and the method's
/// statements, parameters (indexes) and the one it returns.
#[derive(Debug, PartialEq)]
struct Prologue {
    body: String,
    gone: Vec<String>,
    texts: Vec<String>,
    args: Vec<usize>,
    ret: usize,
}

/// A constructor body's statements before its `super(...)` or `this(...)` call that
/// only act (calls whose values go unused, reading parameters and literals; Java does
/// not let them come first) moved into a static method of the class, `name`, called
/// where the call first reads a parameter, nothing computed before it: they still run
/// first, in their order, before anything the call computes. The parameters `params`
/// (name and type as declared). The body, the variables gone, and the method's text
/// (its statements and the parameter it returns, for [`prologue_method`]); None when
/// the body has no such statements or they read anything else.
fn prologue_call(
    body: &str,
    params: &[(String, String)],
    hidden: &[String],
    name: &str,
    is_class: &dyn Fn(&str) -> bool,
) -> Option<Prologue> {
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    let calls: Vec<usize> = (0..lines.len())
        .filter(|&k| {
            lines.get(k).is_some_and(|l| {
                let t = l.trim_start();
                t.starts_with("super(") || t.starts_with("this(")
            })
        })
        .collect();
    let [call_at] = calls.as_slice() else {
        return None;
    };
    let call_at = *call_at;
    let call = lines.get(call_at)?;
    if !call.starts_with("        ")
        || call.starts_with("         ")
        || !call.trim_end().ends_with(");")
    {
        return None;
    }
    let quiet =
        |t: &str| t.is_empty() || t.starts_with("//") || (t.starts_with("/*") && t.ends_with("*/"));
    let literal = |e: &str| {
        let number = e.strip_prefix('-').unwrap_or(e);
        (number.starts_with(|c: char| c.is_ascii_digit())
            && number
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.'))
            || (e.len() >= 2
                && e.starts_with('"')
                && e.ends_with('"')
                && !e
                    .get(1..e.len() - 1)
                    .is_some_and(|m| m.contains(['"', '\\'])))
    };
    // Literals set to temporaries, the statements that act, and where the others start.
    let mut literals: Vec<(usize, String, String)> = Vec::new();
    let mut acts: Vec<usize> = Vec::new();
    let mut defs_from: Option<usize> = None;
    for k in steps(0..call_at) {
        let l = lines.get(k)?;
        let t = l.trim();
        if quiet(t) {
            continue;
        }
        if !l.starts_with("        ") || l.starts_with("         ") || !t.ends_with(';') {
            return None;
        }
        let def = t.strip_suffix(';').and_then(|r| r.split_once(" = "));
        match def {
            Some((v, e)) if is_temp(v) && literal(e) && defs_from.is_none() => {
                literals.push((k, v.to_string(), e.to_string()));
            }
            Some(_) => {
                defs_from.get_or_insert(k);
            }
            None => {
                // A call whose value goes unused, before any other statement.
                let head = t.split('(').next().unwrap_or("");
                if defs_from.is_some()
                    || !t.ends_with(");")
                    || head.is_empty()
                    || head.contains(' ')
                    || head == "super"
                    || head == "this"
                    || t.contains("->")
                {
                    return None;
                }
                acts.push(k);
            }
        }
    }
    if acts.is_empty() || call.contains("->") {
        return None;
    }
    // The literals read by them written in place (read nowhere else).
    let mut texts: Vec<String> = Vec::new();
    let mut gone_lines: Vec<usize> = acts.clone();
    let mut gone: Vec<String> = Vec::new();
    let acts_text: String = acts.iter().filter_map(|&k| lines.get(k).copied()).collect();
    for (k, v, _) in &literals {
        let n = reads_of(&acts_text, v).len();
        if n == 0 {
            continue;
        }
        if reads_of(body, v).len() != n + 1 {
            return None;
        }
        gone_lines.push(*k);
        gone.push(v.clone());
    }
    for &k in &acts {
        let mut t = lines.get(k)?.trim().to_string();
        for (_, v, e) in literals.iter().filter(|(_, v, _)| gone.contains(v)) {
            for at in reads_of(&t, v).into_iter().rev() {
                t.replace_range(at..at + v.len(), e);
            }
        }
        texts.push(t);
    }
    // They read parameters set nowhere, and nothing else.
    let mut used: Vec<usize> = Vec::new();
    for t in &texts {
        let mut rest = t.clone();
        for (i, (p, _)) in params.iter().enumerate() {
            let at = reads_of(&rest, p);
            if at.is_empty() {
                continue;
            }
            if !word_name(p) || sets_of(&lines, p) != 0 {
                return None;
            }
            if !used.contains(&i) {
                used.push(i);
            }
            for a in at.into_iter().rev() {
                rest.replace_range(a..a + p.len(), "");
            }
        }
        // `this`, a temporary, or a parameter the header does not show (an outer
        // instance, an enum constant's name or ordinal).
        if rest.contains("this")
            || lines_temps(&rest)
            || hidden.iter().any(|h| !reads_of(&rest, h).is_empty())
        {
            return None;
        }
    }
    // The rest, the values set before the call written into it.
    let kept: String = lines
        .iter()
        .enumerate()
        .filter(|(k, _)| !gone_lines.contains(k))
        .map(|(_, l)| *l)
        .collect();
    let left = literals.iter().any(|(_, v, _)| !gone.contains(v));
    let (mut kept, more) = if defs_from.is_some() || left {
        inline_ctor_prefix(&kept, is_class)?
    } else {
        (kept, Vec::new())
    };
    gone.extend(more);
    // Where the call first reads a parameter, nothing computed before it.
    let kept_lines: Vec<&str> = kept.split_inclusive('\n').collect();
    let at = kept_lines.iter().steps().position(|l| {
        let t = l.trim_start();
        t.starts_with("super(") || t.starts_with("this(")
    })?;
    let call_text = kept_lines.get(at)?.to_string();
    let first = params
        .iter()
        .enumerate()
        .filter(|(_, (p, _))| word_name(p))
        .filter_map(|(i, (p, _))| reads_of(&call_text, p).first().map(|&a| (a, i)))
        .min()?;
    let (pos, ret) = first;
    let (p, _) = params.get(ret)?;
    let lead = call_text.get(..pos)?.trim_start();
    // Before it only the call's opening, parameters, literals and operators: a field
    // read there would come before the statements.
    let word_char = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$' || c == '.';
    // Literals' insides left out (`inert_before` judges them).
    let unquoted = without_literals(lead)?;
    let mut words: Vec<(&str, bool)> = Vec::new();
    let mut rest = unquoted.as_str();
    while let Some(at) = rest.find(word_char) {
        let tail = rest.get(at..).unwrap_or("");
        let len = tail.find(|c: char| !word_char(c)).unwrap_or(tail.len());
        let after = tail.get(len..).unwrap_or("");
        words.push((
            tail.get(..len).unwrap_or(""),
            after.trim_start().starts_with('('),
        ));
        rest = after;
    }
    let primitive = |w: &str| {
        matches!(
            w,
            "boolean" | "byte" | "short" | "char" | "int" | "long" | "float" | "double"
        )
    };
    let words_ok = words.iter().all(|&(w, call)| {
        // A call's head: [`inert_before`] judges it.
        call || matches!(w, "new" | "super" | "this" | "null" | "true" | "false")
            || w.starts_with(|c: char| c.is_ascii_digit())
            // A class named in a cast (a field read is refused above).
            || is_class(w)
            || primitive(w)
    });
    if sets_of(&kept_lines, p) != 0 || !words_ok || !inert_before(lead, is_class) {
        return None;
    }
    let mut args = used.clone();
    if !args.contains(&ret) {
        args.push(ret);
    }
    args.sort_unstable();
    let passed: Vec<&str> = args
        .iter()
        .filter_map(|&i| params.get(i).map(|(n, _)| n.as_str()))
        .collect();
    let mut new_call = call_text.clone();
    new_call.replace_range(
        pos..pos + p.len(),
        &format!("{name}({})", passed.join(", ")),
    );
    let start: usize = kept_lines.iter().take(at).map(|l| l.len()).sum();
    kept.replace_range(start..start + call_text.len(), &new_call);
    Some(Prologue {
        body: kept,
        gone,
        texts,
        args,
        ret,
    })
}

/// Text `t` with the insides of its string and character literals left out (each
/// written empty); None when one is not closed.
fn without_literals(t: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = t.chars();
    while let Some(c) = chars.next() {
        if c != '"' && c != '\'' {
            out.push(c);
            continue;
        }
        out.push(c);
        loop {
            match chars.next()? {
                '\\' => {
                    chars.next()?;
                }
                e if e == c => break,
                _ => {}
            }
        }
        out.push(c);
    }
    Some(out)
}

/// Body `body` with each `Y = new T(); /* not initialized */` whose constructor call
/// comes later as `X.<init>(args); /* T */` (a `new` the writer could not fold: control
/// joins or a try boundary between) written as one `X = <made>;` at the call, `made(call)`
/// being the expression a folded `new` is (`new T(args)`, `outer.new T(args)`), and the
/// `new` gone: before its constructor the object can only be copied. The allocation,
/// and the class initialization it may start, then comes after the statements that were
/// between, across a `try` boundary too: an error the allocation itself throws (out of
/// memory, the class failing to initialize) may meet another handler; refusing that
/// loses classes that otherwise compile. `X` is `Y` or the end of a chain of up to four
/// copies from it (`W = Y;`, `X = W;`; each copy read by the next alone, all gone too).
/// One `new` and one call, `X` read nowhere between. None when there is none.
fn late_new(body: &str, made: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let mut lines: Vec<String> = body.split_inclusive('\n').map(str::to_string).collect();
    let note = Note::NotInitialized.to_string();
    let reads = |lines: &[String], name: &str| -> usize {
        lines.iter().map(|l| reads_of(l, name).len()).sum()
    };
    let mut changed = false;
    for k in steps(0..lines.len()) {
        let Some(line) = lines.get(k) else {
            continue;
        };
        let t = line.trim();
        let Some(expr) = made(t) else {
            continue;
        };
        let Some((x, rest)) = t.split_once(".<init>(") else {
            continue;
        };
        let Some(ty) = rest
            .rsplit_once("); /* ")
            .and_then(|(_, ty)| ty.strip_suffix(" */"))
        else {
            continue;
        };
        if !word_name(x) {
            continue;
        }
        let at = |want: &str| -> Vec<usize> {
            (0..lines.len())
                .filter(|&n| lines.get(n).is_some_and(|l| l.trim() == want))
                .collect()
        };
        let calls = lines
            .iter()
            .filter(|l| l.trim().starts_with(&format!("{x}.<init>(")))
            .count();
        // The `new`, of `x` itself or of what `x` copies, through copies (latest first).
        let mut copies: Vec<usize> = Vec::new();
        let mut cur = x.to_string();
        let n = loop {
            match at(&format!("{cur} = new {ty}(); {note}")).as_slice() {
                [n] => break Some(*n),
                [] => {}
                _ => break None,
            }
            let froms: Vec<usize> = (0..k)
                .filter(|&c| {
                    lines.get(c).is_some_and(|l| {
                        l.trim()
                            .strip_prefix(cur.as_str())
                            .and_then(|r| r.strip_prefix(" = "))
                            .and_then(|r| r.strip_suffix(';'))
                            .is_some_and(word_name)
                    })
                })
                .collect();
            let ([c], true) = (froms.as_slice(), copies.len() < 4) else {
                break None;
            };
            let y = lines
                .get(*c)
                .and_then(|l| l.trim().split_once(" = "))
                .map(|(_, r)| r.trim_end_matches(';').to_string())
                .unwrap_or_default();
            // `y` set once and read by this copy alone.
            if reads(&lines, &y) != 2 {
                break None;
            }
            copies.push(*c);
            cur = y;
        };
        let Some(n) = n else {
            continue;
        };
        // In order: the `new`, the copies, the call.
        let mut order: Vec<usize> = vec![n];
        order.extend(copies.iter().rev());
        order.push(k);
        let quiet = |from: usize, to: usize, name: &str| {
            lines
                .get(from..to)
                .is_some_and(|between| between.iter().all(|l| reads_of(l, name).is_empty()))
        };
        let first_copy = copies.first().copied();
        let ok = calls == 1
            && order.windows(2).all(|w| w.first() < w.get(1))
            && match first_copy {
                None => quiet(n + 1, k, x),
                Some(c) => quiet(c + 1, k, x) && quiet(n + 1, c, x),
            };
        if !ok {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let new_text = format!("{}{x} = {expr};\n", line.get(..indent).unwrap_or(""));
        if let Some(l) = lines.get_mut(k) {
            *l = new_text;
        }
        for gone in std::iter::once(n).chain(copies) {
            if let Some(l) = lines.get_mut(gone) {
                l.clear();
            }
        }
        changed = true;
    }
    changed.then(|| lines.concat())
}

/// The declared types of the temporaries of body `body` and of its parameters (names
/// `names`, types `types`); None for a name declared twice.
fn local_decls(body: &str, names: &[String], types: &[String]) -> HashMap<String, Option<String>> {
    let mut decls: HashMap<String, Option<String>> = HashMap::new();
    for l in steps(body.lines()) {
        let Some(d) = l.strip_prefix("        ").and_then(|d| d.strip_suffix(';')) else {
            continue;
        };
        if d.starts_with([' ', '/']) || d.contains(['=', '(']) {
            continue;
        }
        if let Some((t, n)) = d.rsplit_once(' ')
            && is_temp(n)
            && !matches!(t, "return" | "throw" | "break" | "continue")
        {
            record_once(&mut decls, n.to_string(), t.to_string());
        }
    }
    for (n, t) in names.iter().zip(types) {
        record_once(&mut decls, n.clone(), t.clone());
    }
    decls
}

/// Records `value` for `key` in `map`, or nothing for it when `key` comes twice (the
/// same text from two places: which one a later pass keeps is not known).
fn record_once(
    map: &mut std::collections::HashMap<String, Option<String>>,
    key: String,
    value: String,
) {
    map.entry(key)
        .and_modify(|e| *e = None)
        .or_insert(Some(value));
}

/// Body `body` of a method whose return type is `ret`, a type variable (or an array of
/// one), with each `return x;` of a local or a parameter `x` (parameters `names` of
/// declared types `types`) declared of another reference type (its erasure, as the
/// instructions know it) that `fits` written `return (ret) x;`: the cast a compiler leaves
/// out of the instructions, or checks against the erasure; `fits` says that check passes
/// for each value the instructions return, giving what goes between the cast and the
/// value (`(java.lang.Object) ` where the check is not known). None when there is none.
pub fn cast_returns(
    body: &str,
    ret: &str,
    names: &[String],
    types: &[String],
    fits: &dyn Fn(&str) -> Option<&'static str>,
) -> Option<String> {
    let primitive = |t: &str| {
        matches!(
            t,
            "boolean" | "byte" | "char" | "short" | "int" | "long" | "float" | "double"
        )
    };
    // The locals declared at the top of the body, by name.
    let mut decls: HashMap<String, Option<String>> = HashMap::new();
    for l in steps(body.lines()) {
        let Some(d) = l.strip_prefix("        ").and_then(|d| d.strip_suffix(';')) else {
            continue;
        };
        if d.starts_with([' ', '/']) || d.contains(['=', '(']) {
            continue;
        }
        if let Some((t, n)) = d.rsplit_once(' ')
            && is_temp(n)
            && !matches!(t, "return" | "throw" | "break" | "continue")
        {
            record_once(&mut decls, n.to_string(), t.to_string());
        }
    }
    for (n, t) in names.iter().zip(types) {
        record_once(&mut decls, n.clone(), t.clone());
    }
    let mut changed = false;
    let mut out = String::with_capacity(body.len() + 16);
    for l in body.split_inclusive('\n') {
        let t = l.trim_start();
        let x = t
            .trim_end()
            .strip_prefix("return ")
            .and_then(|x| x.strip_suffix(';'));
        let cast = x.and_then(|x| {
            decls
                .get(x)
                .and_then(Option::as_deref)
                .filter(|d| *d != ret && !primitive(d))
                .and_then(fits)
                .map(|via| (x, via))
        });
        match cast {
            Some((x, via)) => {
                let ind = l.len() - t.len();
                out.push_str(l.get(..ind)?);
                out.push_str(&format!("return ({ret}) {via}{x};"));
                out.push_str(l.get(l.trim_end().len()..)?);
                changed = true;
            }
            None => out.push_str(l),
        }
    }
    changed.then_some(out)
}

/// Argument `a` as a choice `c ? t : f` (one ` : `; not another choice inside): its
/// parts. A branch the caller reads as a name is one.
fn choice(a: &str) -> Option<(&str, &str, &str)> {
    if a.matches(" : ").count() != 1 {
        return None;
    }
    let (c, rest) = a.split_once(" ? ")?;
    let (t, f) = rest.split_once(" : ")?;
    Some((c, t, f))
}

/// Methods of a class by name and number of parameters (None when two share them), each
/// with the class type variable erased to `Object` that each parameter takes, if any.
pub type VarSlots = HashMap<(String, usize), Option<Vec<Option<String>>>>;

/// Body `body` of an instance method (parameters `names` of declared types `types`) with
/// each local declared `java.lang.Object` (the erasure of a type variable, as the
/// instructions know it) passed whole to a parameter of a method of the class (`this.m(..)`
/// as a statement, its value maybe set or returned; a constructor of it, `this(..)`, under
/// the name `this`; `methods`) or stored in a field of it
/// (`this.f = x;`; `fields`, by name) whose type is a class type variable (for a
/// parameter, one of type `Object`, so the method chosen stays) written `(T) x`: the
/// unchecked cast a compiler leaves out, as the reference inserts at such a use (a branch of a
/// choice with `null` too). Two methods (or constructors) of a name and number of
/// parameters: none, even at a place only one takes a type variable, as the cast could
/// make that one apply where another applied before (it may then be chosen, or the call
/// be ambiguous: `m(T, Object)` and `m(Object, String)` for `m((T) o, s)`). The method's own
/// type variables `shadowed` name other types there: not cast to. None when there is none.
pub fn cast_uses(
    body: &str,
    names: &[String],
    types: &[String],
    methods: &VarSlots,
    fields: &HashMap<String, Option<String>>,
    shadowed: &[String],
) -> Option<String> {
    const OBJECT: &str = "java.lang.Object";
    // The locals declared at the top of the body and the parameters, by name.
    let mut decls: HashMap<String, Option<String>> = HashMap::new();
    for l in steps(body.lines()) {
        let Some(d) = l.strip_prefix("        ").and_then(|d| d.strip_suffix(';')) else {
            continue;
        };
        if d.starts_with([' ', '/']) || d.contains(['=', '(']) {
            continue;
        }
        if let Some((t, n)) = d.rsplit_once(' ')
            && is_temp(n)
            && !matches!(t, "return" | "throw" | "break" | "continue")
        {
            record_once(&mut decls, n.to_string(), t.to_string());
        }
    }
    for (n, t) in names.iter().zip(types) {
        record_once(&mut decls, n.clone(), t.clone());
    }
    let erased = |x: &str| decls.get(x).and_then(Option::as_deref) == Some(OBJECT);
    let usable = |v: &str| !shadowed.iter().any(|s| s == v);
    let mut changed = false;
    let mut out = String::with_capacity(body.len() + 16);
    for l in body.split_inclusive('\n') {
        let t = l.trim_start();
        let ind = l.len() - t.len();
        let stmt = t.trim_end();
        let line = (|| {
            let e = stmt.strip_suffix(';')?;
            // A field set: `this.f = x`.
            if let Some((f, x)) = e.strip_prefix("this.").and_then(|r| r.split_once(" = "))
                && word_name(f)
            {
                let v = fields.get(f)?.as_deref().filter(|v| usable(v))?;
                return erased(x).then(|| format!("this.{f} = ({v}) {x};"));
            }
            // A call, alone, set to a local or returned.
            let (lead, call) = if let Some(c) = e.strip_prefix("return ") {
                ("return ", c)
            } else if let Some((n, c)) = e.split_once(" = ")
                && word_name(n)
            {
                (e.get(..n.len() + 3)?, c)
            } else {
                ("", e)
            };
            // `this(..)`: a constructor, a statement alone.
            let (dot, rest) = match call.strip_prefix("this.") {
                Some(r) => (".", r),
                None if lead.is_empty() && call.starts_with("this(") => ("", call),
                None => return None,
            };
            let (m, args) = rest.split_once('(')?;
            let args = args.strip_suffix(')')?;
            if !dot.is_empty() && !word_name(m) {
                return None;
            }
            let args = if args.is_empty() {
                Vec::new()
            } else {
                split_args(args)?
            };
            let slots = methods.get(&(m.to_string(), args.len()))?.as_ref()?;
            let mut any = false;
            let written: Vec<String> = args
                .iter()
                .zip(slots)
                .map(|(a, v)| {
                    let a = a.trim();
                    let Some(v) = v.as_deref().filter(|v| usable(v)) else {
                        return a.to_string();
                    };
                    if erased(a) {
                        any = true;
                        return format!("({v}) {a}");
                    }
                    // A choice between such locals and `null` (as Kotlin's default
                    // arguments write): each local cast.
                    match choice(a) {
                        Some((c, t, f))
                            if [t, f].iter().all(|b| *b == "null" || erased(b))
                                && (erased(t) || erased(f)) =>
                        {
                            any = true;
                            let cast = |b: &str| {
                                if erased(b) {
                                    format!("({v}) {b}")
                                } else {
                                    b.to_string()
                                }
                            };
                            format!("{c} ? {} : {}", cast(t), cast(f))
                        }
                        _ => a.to_string(),
                    }
                })
                .collect();
            let m = if dot.is_empty() { "" } else { m };
            any.then(|| format!("{lead}this{dot}{m}({});", written.join(", ")))
        })();
        match line {
            Some(n) => {
                out.push_str(l.get(..ind)?);
                out.push_str(&n);
                out.push_str(l.get(ind + stmt.len()..)?);
                changed = true;
            }
            None => out.push_str(l),
        }
    }
    changed.then_some(out)
}

/// The text of the static method `name` that throws its argument unchecked: Java infers
/// a type variable only thrown as `RuntimeException`, and the object thrown is the same.
pub fn sneaky_method(name: &str) -> String {
    format!(
        "    private static <X extends java.lang.Throwable> java.lang.RuntimeException \
         {name}(java.lang.Throwable v0) throws X {{\n        throw (X) v0;\n    }}\n"
    )
}

/// Body `body` (of a method with parameters `names` of declared types `types`) with each
/// `throw x;` of a local or parameter declared once of a type `checked` takes, or `throw
/// new T(...);` of one, written `throw name(x);`: the static method [`sneaky_method`]
/// throwing it unchecked, as the language that wrote it (Kotlin) does not check
/// exceptions. In a `try` body only when each `catch` of it (and of the ones around it)
/// takes types `free` takes, or types `guarded` takes and does not rethrow its parameter
/// ([`catchable`] then has the `try` seen to throw them; the object thrown is the same):
/// a `catch` of another checked type would then catch nothing Java sees thrown. A catch
/// parameter (not declared at the top) is left: Java lets it rethrow what its `try`
/// throws. None when there is none.
pub fn sneaky_throws(
    body: &str,
    names: &[String],
    types: &[String],
    checked: &dyn Fn(&str) -> bool,
    free: &dyn Fn(&str) -> bool,
    guarded: &dyn Fn(&str) -> bool,
    name: &str,
) -> Option<String> {
    let decls = local_decls(body, names, types);
    if !body.contains("throw ") {
        return None;
    }
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    // Whether the `catch` clauses of the `try` opening at line `k` (indentation `ind`)
    // all take types `free` takes: false unless its clauses are read to the brace closing
    // them.
    let catches_free = |k: usize, ind: usize| {
        let mut ok = true;
        let mut clauses = false;
        for (j, l) in steps(lines.iter().enumerate().skip(k + 1)) {
            let t = l.trim_start();
            let i = l.len() - t.len();
            if t.trim_end().is_empty() || i > ind {
                continue;
            }
            if i < ind {
                return false;
            }
            let t = t.trim_end();
            match t
                .strip_prefix("} catch (")
                .and_then(|c| c.strip_suffix(") {"))
            {
                Some(c) => {
                    let (types, param) = c.rsplit_once(' ').unwrap_or((c, ""));
                    let rethrows = clause_rethrows(&lines, j, ind, param);
                    ok &= types
                        .split(" | ")
                        .all(|t| free(t) || (guarded(t) && !rethrows));
                    clauses = true;
                }
                None if t == "} finally {" => clauses = true,
                None => return ok && clauses && t == "}",
            }
        }
        false
    };
    // The `try` bodies open at each line: indentation, line, and whether its catches are
    // all free (judged when needed).
    let mut tries: Vec<(usize, usize, Option<bool>)> = Vec::new();
    let mut changed = false;
    let mut out = String::with_capacity(body.len() + 32);
    for (k, l) in steps(lines.iter().enumerate()) {
        let t = l.trim_start();
        let ind = l.len() - t.len();
        let stmt = t.trim_end();
        // A `try` body ends where its `catch`/`finally` (or brace) comes at its indentation.
        if tries
            .last()
            .is_some_and(|&(i, _, _)| ind <= i && stmt.starts_with('}'))
        {
            tries.pop();
        }
        if stmt == "try {" {
            tries.push((ind, k, None));
        }
        let x = stmt
            .strip_prefix("throw ")
            .and_then(|x| x.strip_suffix(';'));
        let ty = x.and_then(|x| match x.strip_prefix("new ") {
            Some(n) => n
                .split_once('(')
                .map(|(c, _)| c.to_string())
                .filter(|c| !c.contains(['<', ' '])),
            None => decls.get(x).cloned().flatten(),
        });
        match (x, ty) {
            // The catches judged when a throw in their `try` would be written, once.
            (Some(x), Some(ty))
                if checked(&ty)
                    && tries
                        .iter_mut()
                        .all(|(i, at, f)| *f.get_or_insert_with(|| catches_free(*at, *i))) =>
            {
                out.push_str(l.get(..ind)?);
                out.push_str(&format!("throw {name}({x});"));
                out.push_str(l.get(ind + stmt.len()..)?);
                changed = true;
            }
            _ => out.push_str(l),
        }
    }
    changed.then_some(out)
}

/// Type `t` without its type arguments (`a.B<? super C>.D<E>` as `a.B.D`); None when
/// they do not balance.
fn raw_type(t: &str) -> Option<String> {
    let mut out = String::with_capacity(t.len());
    let mut depth = 0u32;
    for c in t.chars() {
        match c {
            '<' => depth += 1,
            '>' => depth = depth.checked_sub(1)?,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    (depth == 0).then_some(out)
}

/// Body `body` with each statement that calls a method on a parameter (names `names`,
/// declared types `types`) whose type has a wildcard argument (`Function1<? super T,
/// Unit>`), alone or with its value put in a temporary, making the call on its raw type:
/// `rN = ((Function1) v1).invoke(r2);`. The body's locals have erased types, which a
/// captured wildcard does not take, and the raw call is the one the instructions make;
/// its value is erased too, which only a temporary (of an erased type) can take. None
/// when there is none.
fn raw_receivers(body: &str, names: &[String], types: &[String]) -> Option<String> {
    let wild: HashMap<&str, String> = names
        .iter()
        .zip(types)
        .filter(|(_, t)| t.contains('?') && !t.ends_with(']') && !t.ends_with("..."))
        .filter_map(|(n, t)| Some((n.as_str(), raw_type(t)?)))
        .collect();
    if wild.is_empty() {
        return None;
    }
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
    let mut out = String::with_capacity(body.len() + 32);
    let mut changed = false;
    for l in body.split_inclusive('\n') {
        let t = l.trim_start();
        let ind = l.len() - t.len();
        // Past `rN = `.
        let at = t
            .split_once(" = ")
            .filter(|(v, _)| is_temp(v))
            .map_or(0, |(v, _)| v.len() + 3);
        let call = t.get(at..).and_then(|c| {
            let end = c.find(|x: char| !ident(x))?;
            let word = c.get(..end)?;
            let rest = c.get(end..)?.strip_prefix('.')?;
            let m = rest.find(|x: char| !ident(x))?;
            let args = rest
                .get(m..)?
                .trim_end()
                .strip_prefix('(')?
                .strip_suffix(");")?;
            // Its parentheses close only at the end: not a call on its value.
            (m > 0 && split_args(args).is_some()).then_some(word)
        });
        match call.and_then(|w| Some((w, wild.get(w)?))) {
            Some((word, raw)) => {
                out.push_str(l.get(..ind + at)?);
                out.push_str(&format!("(({raw}) {word})"));
                out.push_str(l.get(ind + at + word.len()..)?);
                changed = true;
            }
            None => out.push_str(l),
        }
    }
    changed.then_some(out)
}

/// One method the instructions call: its written name (`<init> C` for a constructor of
/// class `C`), and its parameter and return types as written.
pub type Called = (String, Vec<String>, String);

/// A statement calling a method, and the classes (as written) that method declares thrown.
pub type Thrown = (String, Vec<Box<str>>);

/// Whether text `t` holds `word` as a whole identifier (`$e`, not `$event`).
fn names_word(t: &str, word: &str) -> bool {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
    t.match_indices(word).any(|(i, _)| {
        !t.get(..i).is_some_and(|h| h.ends_with(ident))
            && !t
                .get(i + word.len()..)
                .is_some_and(|r| r.starts_with(ident))
    })
}

/// Whether a `catch` clause of the `try` opening at line `k` of `lines` (indentation
/// `ind`) rethrows its parameter (`throw e;` in its body).
fn rethrows(lines: &[&str], k: usize, ind: usize) -> bool {
    let mut it = lines.iter().skip(k + 1);
    while let Some(l) = it.next() {
        let t = l.trim();
        let i = l.len() - l.trim_start().len();
        if t.is_empty() || i > ind {
            continue;
        }
        if i < ind {
            return false;
        }
        let Some((_, name)) = t
            .strip_prefix("} catch (")
            .and_then(|c| c.strip_suffix(") {"))
            .and_then(|c| c.rsplit_once(' '))
        else {
            if t == "} finally {" {
                continue;
            }
            return false;
        };
        let rethrow = format!("throw {name};");
        if it
            .clone()
            .take_while(|b| b.trim().is_empty() || b.len() - b.trim_start().len() > ind)
            .any(|b| b.trim() == rethrow)
        {
            return true;
        }
    }
    false
}

/// Where a value goes, for [`bool_int`] and the casts written with it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Site {
    /// A call argument.
    Call,
    /// A field or array element.
    Store,
    /// The method's return value.
    Return,
}

/// Operand `text`, of declared type `have`, going where a `want` value goes, when one is
/// boolean and the other integral: a boolean variable is `(x ? 1 : 0)` (cast to a
/// narrower type), an integral one `x != 0`; the instructions hold both as the same
/// 32-bit value, `false` as 0. A boolean field or array element keeps the low 8 bits of
/// what is stored (`store`): `(x & 0xff) != 0`. None otherwise, and for literals (`0`,
/// `false`: a constant is written as its use takes it).
pub fn bool_int(want: &str, have: Option<&str>, text: &str, store: bool) -> Option<String> {
    let literal = text
        .strip_prefix('-')
        .unwrap_or(text)
        .starts_with(|c: char| c.is_ascii_digit())
        || matches!(text, "true" | "false" | "null");
    let integral = |t: &str| matches!(t, "int" | "short" | "char" | "byte");
    if literal {
        return None;
    }
    let name = text
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '.'));
    let operand = if name {
        text.to_string()
    } else {
        format!("({text})")
    };
    if integral(want) && have == Some("boolean") {
        // Narrower: each constant cast (the choice of the type), as the reference writes it.
        return Some(match want {
            "int" => format!("({operand} ? 1 : 0)"),
            _ => format!("({operand} ? ({want}) 1 : ({want}) 0)"),
        });
    }
    if want == "boolean" && have.is_some_and(integral) {
        return Some(if store {
            format!("({operand} & 0xff) != 0")
        } else {
            format!("{operand} != 0")
        });
    }
    None
}

/// The name of the static method [`sneaky_method`] writes.
pub const SNEAKY: &str = "$sneakyThrow";

/// The name of the exception [`checked_calls`] catches.
const RETHROWN: &str = "$e";

/// Body `body` with each statement `thrown` lists, whose method declares a class thrown
/// that `checked` takes (a checked exception the method writing it neither declares nor
/// is known to catch), enclosed in a `try` catching every exception and throwing it again
/// through the static method `name` ([`sneaky_method`]): the same exception goes on, as
/// the language that wrote it (Kotlin) does not check exceptions. Statements are matched
/// by their text, which later passes may have changed (then left); those in the body of a
/// `try` with a clause rethrowing its parameter are left too. None when there is none, or
/// the body names the `catch` parameter already.
pub fn checked_calls(
    body: &str,
    thrown: &[Thrown],
    checked: &dyn Fn(&str) -> bool,
    name: &str,
) -> Option<String> {
    if thrown.is_empty() || names_word(body, RETHROWN) {
        return None;
    }
    let throwing: std::collections::HashSet<&str> = thrown
        .iter()
        .filter(|(_, t)| t.iter().any(|t| checked(t)))
        .map(|(s, _)| s.as_str())
        .collect();
    if throwing.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(body.len());
    let mut changed = false;
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    // Indentation of the `try` statements whose body the line is in, and whether a
    // `catch` of it rethrows its parameter.
    let mut tries: Vec<(usize, bool)> = Vec::new();
    for (k, l) in steps(lines.iter().enumerate()) {
        let line = l.trim_end_matches('\n');
        let stmt = line.trim_start();
        let ind = line.get(..line.len() - stmt.len()).unwrap_or_default();
        if !stmt.is_empty() {
            while tries.last().is_some_and(|&(t, _)| ind.len() <= t) {
                tries.pop();
            }
        }
        // In the body of a `try` with a clause rethrowing its parameter: that throws what
        // the `try` can (Java's precise rethrow), which this one would no longer.
        if !stmt.is_empty() && !tries.iter().any(|t| t.1) && throwing.contains(stmt) {
            let _ = writeln!(out, "{ind}try {{");
            let _ = writeln!(out, "{ind}    {stmt}");
            let _ = writeln!(out, "{ind}}} catch (java.lang.Throwable {RETHROWN}) {{");
            let _ = writeln!(out, "{ind}    throw {name}({RETHROWN});");
            let _ = writeln!(out, "{ind}}}");
            changed = true;
        } else {
            if stmt == "try {" {
                tries.push((ind.len(), rethrows(&lines, k, ind.len())));
            }
            out.push_str(l);
        }
    }
    changed.then_some(out)
}

/// Body `body` (after head `head`, which declares its temporaries) with each parameter
/// (names `names`, declared types `types`) whose type has a wildcard argument used whole
/// where a value of another parameterization goes written on a raw type: stored in a
/// field (`a.f = (Function0) v1;`) or returned, on its own; an argument of a call that
/// is the whole statement, alone or with its value put in a temporary
/// (`r0 = a.m((java.util.List) v2);`), on the type of that parameter
/// of the method the instructions call there (`calls`; `this(...)` and `super(...)`
/// calling the constructors of classes `ctors`). A captured wildcard takes none
/// of the types Kotlin's variance lets it pass; the raw value is the one the
/// instructions pass, and goes where any parameterization of its class does.
///
/// A call is written so only when it has one such argument (casting more can make two
/// overloads equally specific), its name and argument count pick one method's types
/// among `calls`, and its value, if any, goes to a temporary declared `Object` or as
/// that method's return type: the call is unchecked then, and Java erases its return
/// type (JLS 15.12.2.6). The cast is to the type the instructions' method takes, so it
/// is that method Java picks. None when there is none.
fn raw_uses(
    body: &str,
    head: &str,
    names: &[String],
    types: &[String],
    calls: &[Called],
    ctors: (&str, Option<&str>),
) -> Option<String> {
    let wild: HashMap<&str, String> = names
        .iter()
        .zip(types)
        .filter(|(_, t)| t.contains('?') && !t.ends_with(']') && !t.ends_with("..."))
        .filter_map(|(n, t)| Some((n.as_str(), raw_type(t)?)))
        .collect();
    if wild.is_empty() {
        return None;
    }
    let raw = |w: &str| wild.get(w.trim()).map(|r| format!("({r}) {}", w.trim()));
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
    let decls = local_decls(&format!("{head}{body}"), names, types);
    let mut out = String::with_capacity(body.len() + 32);
    let mut changed = false;
    for l in body.split_inclusive('\n') {
        let t = l.trim_start();
        let ind = l.len() - t.len();
        let stmt = t.trim_end();
        let line = (|| {
            let e = stmt.strip_suffix(';')?;
            if let Some(v) = e.strip_prefix("return ") {
                return Some(format!("return {};", raw(v)?));
            }
            // A field set: `a.f = v`.
            if let Some((lhs, v)) = e.split_once(" = ")
                && lhs.contains('.')
                && !lhs.contains(['(', '[', ' '])
                && let Some(r) = raw(v)
            {
                return Some(format!("{lhs} = {r};"));
            }
            // A call, alone or set to a temporary.
            let temp = e.split_once(" = ").map(|(v, _)| v).filter(|v| is_temp(v));
            let at = temp.map_or(0, |v| v.len() + 3);
            let call = e.get(at..)?.strip_suffix(')')?;
            let mut depth = 0i32;
            let mut open = None;
            for (i, c) in call.char_indices().rev() {
                match c {
                    ')' => depth += 1,
                    '(' if depth == 0 => {
                        open = Some(i);
                        break;
                    }
                    '(' => depth -= 1,
                    '"' | '\'' => return None,
                    _ => {}
                }
            }
            let open = open?;
            let head = call.get(..open)?;
            let made = head.strip_prefix("new ");
            let name = match made {
                Some(c) if !c.is_empty() && c.chars().all(|c| ident(c) || c == '.') => {
                    format!("<init> {c}")
                }
                Some(_) => return None,
                None if head == "this" => format!("<init> {}", ctors.0),
                None if head == "super" => format!("<init> {}", ctors.1?),
                None => {
                    let (recv, m) = head.rsplit_once('.').unwrap_or(("", head));
                    // A name, or a parameter cast to its raw type: `((a.F) v1)`.
                    let path = |r: &str| r.chars().all(|c| ident(c) || c == '.');
                    let cast_recv = recv
                        .strip_prefix("((")
                        .and_then(|r| r.strip_suffix(')'))
                        .and_then(|r| r.split_once(") "))
                        .is_some_and(|(t, w)| path(t) && w.chars().all(ident));
                    if m.is_empty() || !m.chars().all(ident) || !(path(recv) || cast_recv) {
                        return None;
                    }
                    m.to_string()
                }
            };
            let args = split_args(call.get(open + 1..)?)?;
            let mut wide = args
                .iter()
                .enumerate()
                .filter(|(_, a)| wild.contains_key(a.trim()));
            let (k, a) = wide.next()?;
            if wide.next().is_some() {
                return None;
            }
            let mut picked = calls
                .iter()
                .filter(|(n, ps, _)| *n == name && ps.len() == args.len());
            let (_, ps, ret) = picked.next()?;
            if picked.any(|(_, qs, r)| qs.get(k) != ps.get(k) || r != ret) {
                return None;
            }
            let ret = made.unwrap_or(ret);
            if let Some(v) = temp
                && !decls.get(v).is_some_and(|t| {
                    t.as_deref()
                        .is_some_and(|t| t == "java.lang.Object" || t == ret)
                })
            {
                return None;
            }
            let ty = ps.get(k)?;
            let written: Vec<String> = args
                .iter()
                .enumerate()
                .map(|(i, x)| match i == k {
                    true => format!("({ty}) {}", a.trim()),
                    false => x.trim().to_string(),
                })
                .collect();
            Some(format!(
                "{}{head}({});",
                e.get(..at).unwrap_or(""),
                written.join(", ")
            ))
        })();
        match line {
            Some(n) => {
                out.push_str(l.get(..ind)?);
                out.push_str(&n);
                out.push_str(l.get(ind + stmt.len()..)?);
                changed = true;
            }
            None => out.push_str(l),
        }
    }
    changed.then_some(out)
}

/// Line `l` with each `q` outside string and character literals, not part of a longer
/// name (`ident` characters or a `.` before it, an `ident` one after it), written `n`.
fn outside_literals(l: &str, q: &str, n: &str, ident: impl Fn(char) -> bool) -> String {
    let mut out = String::with_capacity(l.len());
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut k = 0;
    while let Some(rest) = l.get(k..) {
        let Some(c) = rest.chars().next() else {
            break;
        };
        if let Some(open) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == open {
                quote = None;
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        } else if rest.starts_with(q)
            && !l
                .get(..k)
                .and_then(|h| h.chars().next_back())
                .is_some_and(|b| ident(b) || b == '.')
            && !rest.get(q.len()..).is_some_and(|a| a.starts_with(&ident))
        {
            out.push_str(n);
            k += q.len();
            continue;
        }
        out.push(c);
        k += c.len_utf8();
    }
    out
}

/// True if statement `t` calls a method by a bare name (`f(`, not `a.f(`, `new A(` or a
/// keyword's parenthesis) or qualified by class `qual` (`qual.f(`), outside literals.
fn calls_unqualified(t: &str, qual: &str) -> bool {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (k, c) in t.char_indices() {
        if let Some(open) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == open {
                quote = None;
            }
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
            continue;
        }
        if c != '(' {
            continue;
        }
        let head = t.get(..k).unwrap_or("");
        let word_at = head.trim_end_matches(ident).len();
        let word = head.get(word_at..).unwrap_or("");
        if word.is_empty() || word.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let before = head.get(..word_at).unwrap_or("");
        if let Some(r) = before.strip_suffix('.') {
            // Not a nested class's constructor (`new qual.A(`).
            if r.strip_suffix(qual).is_some_and(|r| {
                !r.ends_with(|c: char| ident(c) || c == '.') && !r.ends_with("new ")
            }) {
                return true;
            }
            continue;
        }
        if before.ends_with("new ")
            || matches!(
                word,
                "if" | "while" | "for" | "switch" | "synchronized" | "catch" | "return" | "throw"
            )
        {
            continue;
        }
        return true;
    }
    false
}

/// The name of the class [`interface_init`] moves an interface's static block into.
pub const INIT_HOLDER: &str = "$Init";

/// Members `members` of interface `qual` (its text after the header, each member at
/// four spaces) with its static block, which Java does not allow in an interface, moved
/// into a nested class [`INIT_HOLDER`] of static fields named as the interface's fields
/// the block assigns, and each of those initialized from the class's (`T f =
/// $Init.f;`). The block runs once, at the first such field's initialization, before any
/// of them is read: a field's name in it is the nested class's own, read qualified by
/// the interface it is written unqualified. None without exactly one such block, without
/// a field it assigns, or with a member named as the class.
pub fn interface_init(members: &str, qual: &str) -> Option<String> {
    let lines: Vec<&str> = members.split_inclusive('\n').collect();
    let mut at = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.trim_end() == "    static {");
    let (from, _) = at.next()?;
    if at.next().is_some() || members.contains(INIT_HOLDER) {
        return None;
    }
    let to = from
        + lines
            .get(from..)?
            .iter()
            .position(|l| l.trim_end() == "    }")?;
    let body = lines.get(from + 1..to)?;
    // Fields declared without a value: `[/* note */ ]modifiers T name;`.
    let field = |l: &str| -> Option<(String, String)> {
        let t = l.strip_prefix("    ")?.trim_end().strip_suffix(';')?;
        if t.starts_with(' ') || t.contains(['(', '=']) {
            return None;
        }
        let t = match t.strip_prefix("/*") {
            Some(r) => r.split_once("*/")?.1.trim_start(),
            None => t,
        };
        let mut rest = t;
        let mut statik = false;
        loop {
            let (w, r) = rest.split_once(' ')?;
            match w {
                "public" | "final" | "transient" | "volatile" => rest = r,
                "static" => {
                    statik = true;
                    rest = r;
                }
                _ => break,
            }
        }
        let (ty, name) = rest.rsplit_once(' ')?;
        (statik && !ty.is_empty()).then(|| (ty.to_string(), name.to_string()))
    };
    let decls: Vec<(usize, String, String)> = lines
        .get(..from)?
        .iter()
        .enumerate()
        .filter_map(|(i, l)| field(l).map(|(t, n)| (i, t, n)))
        .collect();
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
    let assigns = |n: &str| {
        body.iter().any(|l| {
            l.trim_start()
                .strip_prefix(n)
                .is_some_and(|r| r.starts_with(" = "))
        })
    };
    // A method of the interface the block calls could read a field the block has set,
    // which the interface's field holds only once the whole block has run ([`SNEAKY`]
    // reads none).
    let sneaky_call = format!("{SNEAKY}(");
    let own_call = body.iter().any(|l| {
        let t = l.trim_start().replace(&sneaky_call, "(");
        !t.starts_with("/*") && !t.starts_with("//") && calls_unqualified(&t, qual)
    });
    if own_call {
        return None;
    }
    let moved: Vec<&(usize, String, String)> =
        decls.iter().filter(|(_, _, n)| assigns(n)).collect();
    if moved.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(members.len() + 64 * moved.len() + 64);
    for (i, l) in steps(lines.iter().enumerate()) {
        if i == from {
            let _ = writeln!(out, "    final class {INIT_HOLDER} {{");
            for (_, t, n) in &moved {
                let _ = writeln!(out, "        static {t} {n};");
            }
            out.push_str("\n        static {\n");
            for b in body {
                let mut b = b.to_string();
                // A read the interface qualifies is of the nested class's field.
                for (_, _, n) in &moved {
                    b = outside_literals(&b, &format!("{qual}.{n}"), n, ident);
                }
                if b.trim().is_empty() {
                    out.push_str(&b);
                } else {
                    out.push_str("    ");
                    out.push_str(&b);
                }
            }
            out.push_str("        }\n    }\n");
            continue;
        }
        if i > from && i <= to {
            continue;
        }
        match moved.iter().find(|(d, _, _)| *d == i) {
            Some((_, _, n)) => {
                let t = l.trim_end();
                out.push_str(t.strip_suffix(';')?);
                let _ = write!(out, " = {INIT_HOLDER}.{n};");
                out.push_str(l.get(t.len()..)?);
            }
            None => out.push_str(l),
        }
    }
    Some(out)
}

/// Whether the `catch` clause opening at line `j` of `lines` (indentation `ind`) with
/// parameter `param` rethrows it (`throw param;` in its body).
fn clause_rethrows(lines: &[&str], j: usize, ind: usize, param: &str) -> bool {
    let rethrow = format!("throw {param};");
    lines
        .iter()
        .skip(j + 1)
        .take_while(|b| {
            let bt = b.trim_start();
            bt.trim_end().is_empty() || b.len() - bt.len() > ind
        })
        .any(|b| b.trim() == rethrow)
}

/// Body `body` with each `try` whose `catch` clauses take a checked exception type
/// (`checked`) opening with `if (false) throw (T) null;` for each such type `T`. Java
/// wants a `try` to be able to throw what its `catch` takes (JLS 11.2.3); the
/// instructions' range may not (a compiler that does not check them split it, or the
/// method it calls declares nothing), and a `throw` under a constant `false` condition
/// is one Java counts and does not run (JLS 14.22). A clause rethrowing its parameter
/// gets none (Java rethrows it as what the `try` throws). None when there is none.
pub fn catchable(body: &str, checked: &dyn Fn(&str) -> bool) -> Option<String> {
    if !body.contains("} catch (") {
        return None;
    }
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    // The checked types the clauses of the `try` opening at line `k` (indentation `ind`)
    // take, in order.
    let taken = |k: usize, ind: usize| -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (j, l) in steps(lines.iter().enumerate().skip(k + 1)) {
            let t = l.trim_start();
            let i = l.len() - t.len();
            if t.trim_end().is_empty() || i > ind {
                continue;
            }
            if i < ind {
                break;
            }
            let t = t.trim_end();
            if let Some(c) = t
                .strip_prefix("} catch (")
                .and_then(|c| c.strip_suffix(") {"))
                .and_then(|c| c.rsplit_once(' '))
            {
                // A clause rethrowing its parameter throws what the `try` can (Java's
                // precise rethrow, JLS 11.2.2): one more type there would be thrown too.
                if clause_rethrows(&lines, j, ind, c.1) {
                    continue;
                }
                for ty in c.0.split(" | ") {
                    if checked(ty) && !out.iter().any(|o| o == ty) {
                        out.push(ty.to_string());
                    }
                }
            } else if t != "} finally {" {
                break;
            }
        }
        out
    };
    let mut out = String::with_capacity(body.len() + 64);
    let mut changed = false;
    for (k, l) in steps(lines.iter().enumerate()) {
        out.push_str(l);
        let t = l.trim_start();
        if t.trim_end() != "try {" {
            continue;
        }
        let ind = l.len() - t.len();
        for ty in taken(k, ind) {
            let _ = writeln!(out, "{}    if (false) throw ({ty}) null;", l.get(..ind)?);
            changed = true;
        }
    }
    changed.then_some(out)
}

/// The arguments of argument list `t` (inside the parentheses), split at commas outside
/// parentheses, brackets, braces and literals; None when they do not balance.
fn split_args(t: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut from = 0;
    // The quote of the literal inside, and whether the last character escapes.
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in t.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push(t.get(from..i)?.to_string());
                from = i + 1;
            }
            _ => {}
        }
        if depth < 0 {
            return None;
        }
    }
    if depth != 0 || quote.is_some() {
        return None;
    }
    if !t.trim().is_empty() {
        out.push(t.get(from..)?.to_string());
    }
    Some(out)
}

/// Whether `t` names a local or parameter (`vN`, `rN`, a debug name): a word, not
/// `this` or a qualified name.
fn word_name(t: &str) -> bool {
    t.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        && t != "this"
        && t != "super"
}

/// Whether text `t` reads a temporary (`rN`).
fn lines_temps(t: &str) -> bool {
    t.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(is_temp)
}

/// A static method `name` running statements `texts` and returning parameter `ret`
/// of the parameters `args` (indexes into `params`, name and type as declared), with
/// the constructor's `throws` clause `throws`; None when a type names a type variable
/// (a static method cannot) or the returned one is not a reference or primitive type.
fn prologue_method(
    name: &str,
    texts: &[String],
    params: &[(String, String)],
    args: &[usize],
    ret: usize,
    throws: &str,
) -> Option<String> {
    let typed = |i: usize| -> Option<(String, String)> {
        let (n, t) = params.get(i)?;
        static_type(t).map(|t| (n.clone(), t))
    };
    if !static_throws(throws) {
        return None;
    }
    let (rn, rt) = typed(ret)?;
    let list: Vec<String> = args
        .iter()
        .map(|&i| typed(i).map(|(n, t)| format!("{t} {n}")))
        .collect::<Option<_>>()?;
    let mut m = format!(
        "    private static {rt} {name}({}){throws} {{\n",
        list.join(", ")
    );
    for t in texts {
        m.push_str(&format!("        {t}\n"));
    }
    m.push_str(&format!("        return {rn};\n    }}\n"));
    Some(m)
}

/// Whether a static method may have `throws` clause `throws` (empty or ` throws ...`):
/// it names no type variable.
fn static_throws(throws: &str) -> bool {
    !throws.contains("/*")
        && throws
            .strip_prefix(" throws ")
            .is_none_or(|l| l.split(", ").all(|t| t.contains('.')))
}

/// Type `t` as a static method may write it (`T...` as `T[]`): each name in it qualified
/// (a class) or a primitive; None when it names a type variable.
fn static_type(t: &str) -> Option<String> {
    let t = t
        .strip_suffix("...")
        .map_or_else(|| t.to_string(), |e| format!("{e}[]"));
    let ok = t
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$' || c == '.'))
        .filter(|w| !w.is_empty())
        .all(|w| {
            w.contains('.')
                || matches!(
                    w,
                    "boolean"
                        | "byte"
                        | "short"
                        | "char"
                        | "int"
                        | "long"
                        | "float"
                        | "double"
                        | "extends"
                        | "super"
                )
        });
    ok.then_some(t)
}

/// The type to cast `null` to when passed as parameter `k` of method `method` from class `from`
/// (raw), so that Java picks that method among its overloads: the parameter's type as written, or
/// where it is a type variable of the method's own with more than one bound, their intersection (as
/// the declaration nearest the receiver's class has it, among its members `from` can access: an
/// override may take the erasure). None when Java could not take that cast there: the receiver's
/// class or a supertype declares the method taking there a type variable Java does not take the
/// erasure of (the app's: [`super::var_params`]; the platform's: `ClspClass::var_params`); a type
/// is one `from` cannot name (see [`nameable_from`]).
fn null_cast(ctx: &Ctx, from: &str, method: u32, k: usize) -> Option<String> {
    let m = ctx.dex.method(method).ok()?;
    let p = ctx.dex.proto(m.proto).ok()?;
    let t = *ctx
        .dex
        .type_list_head(p.parameters_off, k.saturating_add(1))
        .ok()?
        .get(k)?;
    let element = ctx.raw_ty(t).trim_end_matches("[]");
    let key = call_key(ctx, method)?;
    let bit = u32::try_from(k).ok().and_then(|k| 1u64.checked_shl(k))?;
    let start = ctx.raw_ty(m.class);
    let mut todo = std::collections::VecDeque::from([start.to_string()]);
    let mut seen: HashSet<String> = HashSet::new();
    // The bounds the nearest declaration gives parameter `k`, once found.
    let mut bounds: Option<Option<&[Box<str>]>> = None;
    while let Some(c) = todo.pop_front() {
        // Past the bound every class left is passed over.
        if seen.len() > 256 {
            break;
        }
        if !seen.insert(c.clone()) {
            continue;
        }
        // Each class's lookups go over its name and the key.
        if !look(ctx, c.len() + key.len()) {
            return None;
        }
        let app = ctx.var_params.get(format!("{c}.{key}").as_str());
        // An app class of a platform class's name stands for it.
        let platform = ctx
            .hierarchy
            .platform()
            .get(&c)
            .filter(|_| ctx.hierarchy.access(&c).is_none())
            .and_then(|pc| pc.var_params.get(key.as_str()));
        if app
            .into_iter()
            .chain(platform)
            .any(|vars| vars.bits & bit != 0)
        {
            return None;
        }
        if bounds.is_none()
            && ctx
                .hierarchy
                .declares_within(&c, &key, start, from, &work(ctx))?
        {
            bounds = Some(app.into_iter().chain(platform).find_map(|vars| {
                vars.bounds
                    .iter()
                    .find(|(j, _)| *j == k)
                    .map(|(_, cs)| &cs[..])
            }));
        }
        let parents = ctx.hierarchy.parents(&c).unwrap_or_default();
        // Each supertype queued is copied.
        if !look(ctx, parents.iter().map(|p| p.len() + 1).sum()) {
            return None;
        }
        todo.extend(parents.iter().map(|p| p.to_string()));
    }
    match bounds.flatten() {
        Some(cs) => cs
            .iter()
            .map(|c| nameable_from(ctx, from, c).then(|| ctx.names.display(c).into_owned()))
            .collect::<Option<Vec<_>>>()
            .map(|v| v.join(" & ")),
        None => nameable_from(ctx, from, element).then(|| ctx.ty(t).to_string()),
    }
}

/// The keys of the methods other than method `method` (called from class `from`, raw,
/// by an instruction of `kind`: 0 virtual, 1 super, 2 direct, 3 static, 4 interface;
/// its receiver's type `recv`, raw, where known) Java could take for the call: of its
/// name and number of parameters, members of its class `owner` (raw) that `from` can
/// access; for a virtual or interface call whose receiver has a subtype of `owner`,
/// members of that subtype.
fn other_overloads(
    ctx: &Ctx,
    from: &str,
    method: u32,
    owner: &str,
    kind: u8,
    recv: Option<&str>,
) -> Vec<Box<str>> {
    let Some(key) = call_key(ctx, method) else {
        return Vec::new();
    };
    let name = key.split('(').next().unwrap_or("");
    let arity = key
        .split_once('(')
        .map(|(_, r)| r.trim_end_matches(')'))
        .filter(|r| !r.is_empty())
        .map_or(0, |r| r.matches(',').count() + 1);
    let class = match (kind, recv) {
        (0 | 4, Some(r)) => Some(r)
            .filter(|t| {
                *t != owner
                    && !t.ends_with("[]")
                    && ctx.hierarchy.assignable_within(t, owner, &work(ctx)) == Some(true)
            })
            .unwrap_or(owner),
        _ => owner,
    };
    ctx.hierarchy
        .overload_keys(class, name, arity, from, &|n| look(ctx, n))
        .unwrap_or_default()
        .into_iter()
        .filter(|k| **k != *key)
        .collect()
}

/// The arguments of a call of method `method` from class `from` (raw) to cast so that Java picks
/// that method: none when, by the arguments' types (`args`, raw, per argument; None for `null`, ""
/// where unknown), none of the other methods Java could take (`others`, their keys:
/// [`other_overloads`]) fits them (as Java's first phase finds: no boxing, no variable arity)
/// unless the called one is more specific than it; otherwise reference arguments of another type
/// than their parameters', first to last, each with the type [`null_cast`] gives (where none, not
/// cast), until none other fits.
fn overload_casts(
    ctx: &Ctx,
    from: &str,
    method: u32,
    others: &[Box<str>],
    args: &[Option<String>],
) -> Vec<(usize, String)> {
    use crate::hierarchy::is_primitive;
    let Some(key) = call_key(ctx, method) else {
        return Vec::new();
    };
    let params = |k: &str| -> Vec<String> {
        let inner = k
            .split_once('(')
            .map(|(_, r)| r.strip_suffix(')').unwrap_or(r))
            .unwrap_or("");
        if inner.is_empty() {
            Vec::new()
        } else {
            inner.split(',').map(str::to_string).collect()
        }
    };
    let called = params(&key);
    // Each test of one type against another goes over both names; once the work is out,
    // no cast is made.
    let out = std::cell::Cell::new(false);
    let assignable = |a: &str, b: &str| -> Option<bool> {
        if out.get() || !look(ctx, a.len() + b.len()) {
            out.set(true);
            return None;
        }
        ctx.hierarchy.assignable_within(a, b, &|n| {
            let ok = look(ctx, n);
            if !ok {
                out.set(true);
            }
            ok
        })
    };
    // An unknown argument fits as its parameter does.
    let fits = |ps: &[String], args: &[Option<String>]| {
        ps.len() == args.len()
            && ps.iter().zip(args).zip(&called).all(|((p, a), c)| match a {
                None => !is_primitive(p),
                Some(a) => {
                    let a = if a.is_empty() { c.as_str() } else { a.as_str() };
                    if is_primitive(a) || is_primitive(p) {
                        widens(a, p)
                    } else {
                        assignable(a, p) != Some(false)
                    }
                }
            })
    };
    if !look(ctx, others.iter().map(|k| k.len()).sum()) {
        return Vec::new();
    }
    let others: Vec<Vec<String>> = others.iter().map(|k| params(k)).collect();
    let mut now = args.to_vec();
    // Java picks, of the methods that fit, the one whose every parameter's type goes
    // where the other's does: the called one, when so for each other that fits.
    let under = |a: &[String], b: &[String]| {
        a.iter().zip(b).all(|(x, y)| {
            if is_primitive(x) || is_primitive(y) {
                widens(x, y)
            } else {
                assignable(x, y) == Some(true)
            }
        })
    };
    let ambiguous =
        |now: &[Option<String>]| others.iter().any(|ps| fits(ps, now) && !under(&called, ps));
    let mut casts = Vec::new();
    for (k, c) in called.iter().enumerate() {
        if !ambiguous(&now) {
            break;
        }
        let Some(a) = now
            .get(k)
            .and_then(|a| a.as_deref())
            .filter(|a| !a.is_empty())
        else {
            continue;
        };
        if a != c
            && !is_primitive(a)
            && let Some(t) = null_cast(ctx, from, method, k)
        {
            casts.push((k, t));
            if let Some(x) = now.get_mut(k) {
                *x = Some(c.clone());
            }
        }
    }
    casts
}

/// Whether a value of primitive type `from` goes where type `to` goes as it is (the same
/// type, or a widening primitive conversion).
fn widens(from: &str, to: &str) -> bool {
    const ORDER: [&str; 6] = ["byte", "short", "int", "long", "float", "double"];
    let rank = |t: &str| ORDER.iter().position(|o| *o == t);
    from == to
        || match (from, rank(to)) {
            ("char", Some(r)) => r >= 2,
            (_, Some(r)) => rank(from).is_some_and(|f| f < r),
            _ => false,
        }
}

/// Whether class `from` (raw) can name type `raw` (no array): a primitive, a platform
/// class, or an app class that it and every class enclosing it are visible from `from`
/// (public; private only within the same outermost class; otherwise the same package).
fn nameable_from(ctx: &Ctx, from: &str, raw: &str) -> bool {
    const PRIMS: [&str; 8] = [
        "boolean", "byte", "short", "char", "int", "long", "float", "double",
    ];
    if PRIMS.contains(&raw) {
        return true;
    }
    let package = |n: &str| {
        n.rfind('.')
            .and_then(|i| n.get(..i))
            .unwrap_or("")
            .to_string()
    };
    let outermost = |n: &str| {
        let simple_at = n.rfind('.').map_or(0, |i| i + 1);
        n.get(simple_at..)
            .and_then(|s| s.find('$'))
            .and_then(|d| n.get(..simple_at + d))
            .unwrap_or(n)
            .to_string()
    };
    let mut cur = raw.to_string();
    for _ in steps(0..64) {
        let Some((flags, inner)) = ctx.hierarchy.access(&cur) else {
            return cur == raw && ctx.hierarchy.platform().get(raw).is_some();
        };
        let ok = if flags & crate::codegen::flags::PUBLIC != 0 {
            true
        } else if flags & crate::codegen::flags::PRIVATE != 0 {
            outermost(&cur) == outermost(from)
        } else {
            package(&cur) == package(from)
        };
        if !ok {
            return false;
        }
        // The class enclosing a member class.
        match (inner, cur.rfind('$')) {
            (true, Some(d)) if d > cur.rfind('.').map_or(0, |i| i + 1) => cur.truncate(d),
            _ => return true,
        }
    }
    false
}

/// `null` when `a` is `null` cast to a type (`(T) null`, `(a.b.T[]) null`), as a call
/// argument picking an overload is written.
fn cast_null(a: &str) -> Option<&'static str> {
    let ty = a.strip_prefix('(')?.strip_suffix(") null")?;
    (!ty.is_empty()
        && ty
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '.' | '[' | ']')))
    .then_some("null")
}

/// Body `body` with the statements opening each labeled block right in it before its
/// `super(...)` or `this(...)` call (`L0010: {`,
/// then one-line statements that neither jump nor close a block, and comments)
/// written before the block instead: the label only matters to the breaks after them.
/// The call among those statements is taken out with them, all after it as it is. None
/// when there are none.
fn label_heads_out(body: &str) -> Option<String> {
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    let mut out = String::with_capacity(body.len());
    let mut moved = false;
    let mut k = 0;
    while let Some(&l) = lines.get(k) {
        k += 1;
        let t = l.trim();
        // Only before the call: the blocks after it stay as they are.
        if l.starts_with("        super(") || l.starts_with("        this(") {
            for rest in steps(lines.get(k - 1..).unwrap_or_default()) {
                out.push_str(rest);
            }
            break;
        }
        let label = l.starts_with("        L")
            && t.strip_suffix(": {").is_some_and(|n| {
                n.strip_prefix('L')
                    .is_some_and(|h| !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()))
            });
        if !label {
            out.push_str(l);
            continue;
        }
        // The lines opening it, one level in, written out.
        let mut last_statement = k;
        let mut j = k;
        while let Some(&h) = lines.get(j).filter(|_| spend(1)) {
            let ht = h.trim();
            if h.strip_prefix("            ")
                .filter(|r| !r.starts_with(' '))
                .is_none()
            {
                break;
            }
            let comment = ht.starts_with("//")
                || (ht.starts_with("/*")
                    && ht.ends_with("*/")
                    && ht.find("*/").is_some_and(|e| e + 2 == ht.len()));
            let jumps = ["return", "throw", "break", "continue", "goto"]
                .iter()
                .any(|w| names_word(ht, w));
            // (A call of a constructor among them too: it is one more statement; the
            // blocks after it stay as they are, see below.)
            let statement = ht.ends_with(';') && !jumps && !ht.contains('}') && !ht.contains("->");
            if !(comment || statement) {
                break;
            }
            j += 1;
            if statement {
                last_statement = j;
            }
        }
        // Up to its last statement (comments after it stay with the block).
        let mut call_out = false;
        if last_statement > k {
            for h in steps(lines.get(k..last_statement).unwrap_or_default()) {
                let ht = h.trim_start();
                call_out |= ht.starts_with("super(") || ht.starts_with("this(");
                out.push_str("        ");
                out.push_str(h.get(12..).unwrap_or(""));
            }
            moved = true;
            k = last_statement;
        }
        out.push_str(l);
        // The call taken out: all after it stays as it is.
        if call_out {
            for rest in steps(lines.get(k..).unwrap_or_default()) {
                out.push_str(rest);
            }
            break;
        }
    }
    moved.then_some(out)
}

/// What [`argument_prologues`] makes: the body, the variables gone and the methods.
#[derive(Debug, PartialEq)]
struct ArgPrologues {
    body: String,
    gone: Vec<String>,
    methods: Vec<String>,
}

/// A constructor body whose statements before its one `super(...)` or `this(...)` call
/// (right in the body; each a line or a block of its own) compute some of the call's
/// arguments, each such argument a variable: the statements split by the argument they
/// compute (a statement only acting going with the next one, those after the last with
/// it), each part moved into a static method of the class (named by `name(k)` for the
/// k-th; None when taken) that runs them and returns the variable, called in the
/// argument's place. Java does not let statements come first; this way they still run
/// in their order, before the call: only when the parts come in the order of their
/// arguments and every other argument computes nothing (names, literals, operators that
/// cannot throw), so nothing runs in a different order. A part's variables are read
/// nowhere else, nor a parameter it sets; it does not name `this`, `super` or a
/// parameter the header does not show (`hidden`), nor leaves the body. A copy `rN =
/// this;` read nowhere is left out, a copy `rN = vM;` of a parameter of the same type set
/// nowhere before the call, read once by the call and nowhere else, written there. The
/// parameters `params` (name and type as declared), the declarations `head` (`T name;`),
/// the constructor's `throws` clause `throws`. None otherwise.
fn argument_prologues(
    body: &str,
    head: &str,
    params: &[(String, String)],
    hidden: &[String],
    name: &dyn Fn(usize) -> Option<String>,
    throws: &str,
) -> Option<ArgPrologues> {
    let thrown_ok = !throws.contains("/*")
        && throws
            .strip_prefix(" throws ")
            .is_none_or(|l| l.split(", ").all(|t| t.contains('.')));
    if !thrown_ok {
        return None;
    }
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    let indent = |l: &str| l.len() - l.trim_start().len();
    let is_call = |l: &str| {
        let t = l.trim_start();
        t.starts_with("super(") || t.starts_with("this(")
    };
    if lines.iter().filter(|l| is_call(l)).count() != 1 {
        return None;
    }
    let call_at = lines.iter().steps().position(|l| is_call(l))?;
    let call_line = lines.get(call_at)?;
    let call = call_line.trim();
    if indent(call_line) != 8 || !call.ends_with(");") || call.contains("->") {
        return None;
    }
    let open = call.find('(')?;
    let callee = call.get(..open)?;
    let mut args: Vec<String> = split_args(call.get(open + 1..call.len() - 2)?)?
        .into_iter()
        .map(|a| a.trim().to_string())
        .collect();
    let rest: String = lines.iter().skip(call_at + 1).copied().collect();
    // The statements: [first line, end).
    let quiet =
        |t: &str| t.is_empty() || t.starts_with("//") || (t.starts_with("/*") && t.ends_with("*/"));
    let mut stmts: Vec<(usize, usize)> = Vec::new();
    // Comments right before the call: its own, kept.
    let mut tail = call_at;
    let mut k = 0;
    while k < call_at {
        let start = k;
        // Comments go with the statement after them.
        while k < call_at && lines.get(k).is_some_and(|l| quiet(l.trim())) {
            k += 1;
        }
        if k == call_at {
            tail = start;
            break;
        }
        let l = lines.get(k)?;
        let t = l.trim();
        if indent(l) != 8 {
            return None;
        }
        k += 1;
        if t.ends_with('{') {
            loop {
                if k >= call_at {
                    return None;
                }
                let l = lines.get(k)?;
                k += 1;
                if indent(l) == 8 {
                    let t = l.trim();
                    if !t.starts_with('}') {
                        return None;
                    }
                    if !t.ends_with('{') {
                        break;
                    }
                }
            }
        } else if !t.ends_with(';') {
            return None;
        }
        stmts.push((start, k));
    }
    if stmts.is_empty() {
        return None;
    }
    let text = |&(a, b): &(usize, usize)| -> String {
        lines.iter().skip(a).take(b - a).copied().collect()
    };
    let texts: Vec<String> = stmts.iter().map(text).collect();
    // Locals declared, with their types.
    let locals: Vec<(String, String)> = head
        .lines()
        .filter_map(|l| {
            let t = l.trim().strip_suffix(';')?;
            if t.contains(" = ") || t.starts_with("/*") || t.starts_with("//") {
                return None;
            }
            let (ty, n) = t.rsplit_once(' ')?;
            word_name(n).then(|| (n.to_string(), ty.to_string()))
        })
        .collect();
    let type_of = |n: &str| {
        locals
            .iter()
            .chain(params.iter())
            .find(|(m, _)| m == n)
            .map(|(_, t)| t.clone())
    };
    let names: Vec<&str> = locals
        .iter()
        .chain(params.iter())
        .map(|(n, _)| n.as_str())
        .collect();
    let has = |t: &str, n: &str| !reads_of(t, n).is_empty();
    let prefix_lines: Vec<&str> = lines.iter().take(call_at).copied().collect();
    let set_before = |n: &str| sets_of(&prefix_lines, n) != 0;
    let others = |s: usize, n: &str| texts.iter().enumerate().any(|(j, t)| j != s && has(t, n));
    // Copies left out or written in the call.
    let mut dropped = vec![false; stmts.len()];
    let mut gone: Vec<String> = Vec::new();
    for (s, t) in texts.iter().enumerate() {
        let Some((x, y)) = t.trim().strip_suffix(';').and_then(|c| c.split_once(" = ")) else {
            continue;
        };
        if !locals.iter().any(|(n, _)| n == x) || others(s, x) || has(&rest, x) {
            continue;
        }
        if y == "this" {
            if args.iter().any(|a| has(a, x)) {
                return None;
            }
        } else {
            let same = params
                .iter()
                .any(|(p, ty)| p == y && type_of(x).as_deref() == Some(ty));
            // Read once in the call.
            let uses: Vec<(usize, usize)> = args
                .iter()
                .enumerate()
                .flat_map(|(i, a)| reads_of(a, x).into_iter().map(move |at| (i, at)))
                .collect();
            let [(i, at)] = uses.as_slice() else {
                continue;
            };
            if !same || set_before(y) {
                continue;
            }
            if let Some(a) = args.get_mut(*i)
                && let (Some(before), Some(after)) = (a.get(..*at), a.get(*at + x.len()..))
            {
                *a = format!("{before}{y}{after}");
            }
        }
        if let Some(d) = dropped.get_mut(s) {
            *d = true;
        }
        gone.push(x.to_string());
    }
    // The statements each argument needs, the last first.
    let mut owner: Vec<Option<usize>> = vec![None; stmts.len()];
    for (i, a) in args.iter().enumerate() {
        let mut need: Vec<&str> = names
            .iter()
            .copied()
            .filter(|n| set_before(n) && has(a, n))
            .collect();
        for s in steps((0..stmts.len()).rev()) {
            let (Some(t), Some(false)) = (texts.get(s), dropped.get(s).copied()) else {
                continue;
            };
            let ls: Vec<&str> = t.split_inclusive('\n').collect();
            if !need.iter().any(|n| sets_of(&ls, n) != 0) {
                continue;
            }
            match owner.get(s).copied().flatten() {
                Some(o) if o != i => return None,
                _ => {}
            }
            if let Some(o) = owner.get_mut(s) {
                *o = Some(i);
            }
            for n in names.iter().copied() {
                if set_before(n) && has(t, n) && !need.contains(&n) {
                    need.push(n);
                }
            }
        }
    }
    // Statements only acting: with the next part, or the last one.
    let mut next: Option<usize> = None;
    for s in steps((0..stmts.len()).rev()) {
        if dropped.get(s).copied() == Some(true) {
            continue;
        }
        match owner.get(s).copied().flatten() {
            Some(o) => next = Some(o),
            None => {
                if let Some(o) = owner.get_mut(s) {
                    *o = next;
                }
            }
        }
    }
    let last = owner.iter().flatten().copied().max()?;
    for (s, o) in owner.iter_mut().enumerate() {
        if o.is_none() && dropped.get(s).copied() == Some(false) {
            *o = Some(last);
        }
    }
    // In the order of their arguments.
    let order: Vec<usize> = owner.iter().flatten().copied().collect();
    if order.windows(2).any(|w| w.first() > w.get(1)) {
        return None;
    }
    let mut parts: Vec<usize> = order.clone();
    parts.dedup();
    // The other arguments compute nothing.
    let primitive = |w: &str| {
        matches!(
            w,
            "boolean" | "byte" | "short" | "char" | "int" | "long" | "float" | "double"
        )
    };
    for (i, a) in args.iter().enumerate() {
        if parts.contains(&i) {
            continue;
        }
        // `null` cast to pick an overload computes nothing either.
        let bare = without_literals(cast_null(a).unwrap_or(a))?;
        // No member, element, division, assignment (shifts' `<<=`, `>>=` among them) or
        // `++`/`--`.
        let compared = ["==", "!=", "<=", ">="]
            .iter()
            .fold(bare.clone(), |t, op| t.replace(op, " "));
        if compared.contains(['.', '[', '/', '%', '{', '='].as_slice())
            || bare.contains("<<=")
            || bare.contains(">>=")
            || bare.contains("++")
            || bare.contains("--")
            || bare.contains("->")
        {
            return None;
        }
        let ok = bare
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
            .filter(|w| !w.is_empty())
            .all(|w| {
                w.starts_with(|c: char| c.is_ascii_digit())
                    || matches!(w, "null" | "true" | "false")
                    || primitive(w)
                    || params.iter().any(|(p, _)| p == w) && !set_before(w)
            });
        if !ok {
            return None;
        }
    }
    let mut methods: Vec<String> = Vec::new();
    for (k, &i) in parts.iter().enumerate() {
        let ret = args.get(i)?.clone();
        let own: Vec<usize> = (0..stmts.len())
            .filter(|&s| owner.get(s).copied().flatten() == Some(i))
            .collect();
        let part: String = own.iter().filter_map(|&s| texts.get(s).cloned()).collect();
        let outside = |n: &str| {
            texts
                .iter()
                .enumerate()
                .any(|(s, t)| !own.contains(&s) && has(t, n))
                || has(&rest, n)
                || args
                    .iter()
                    .enumerate()
                    .any(|(j, a)| has(a, n) && (j != i || *a != n))
        };
        if ["this", "super", "return", "goto"]
            .iter()
            .any(|w| names_word(&part, w))
            || hidden.iter().any(|h| has(&part, h))
        {
            return None;
        }
        let part_lines: Vec<&str> = part.split_inclusive('\n').collect();
        let mut decls: Vec<String> = Vec::new();
        for (n, ty) in &locals {
            if !has(&part, n) {
                continue;
            }
            if sets_of(&part_lines, n) == 0 || outside(n) {
                return None;
            }
            decls.push(format!("        {} {n};\n", static_type(ty)?));
            gone.push(n.clone());
        }
        let mut passed: Vec<String> = Vec::new();
        let mut list: Vec<String> = Vec::new();
        for (p, ty) in params {
            if !has(&part, p) {
                continue;
            }
            if set_before(p) && outside(p) {
                return None;
            }
            passed.push(p.clone());
            list.push(format!("{} {p}", static_type(ty)?));
        }
        // The argument a variable the part sets.
        if !word_name(&ret) || sets_of(&part_lines, &ret) == 0 {
            return None;
        }
        let rt = static_type(&type_of(&ret)?)?;
        let m_name = name(k)?;
        let mut m = format!(
            "    private static {rt} {m_name}({}){throws} {{\n",
            list.join(", ")
        );
        for d in &decls {
            m.push_str(d);
        }
        m.push_str(&part);
        m.push_str(&format!("        return {ret};\n    }}\n"));
        methods.push(m);
        if let Some(a) = args.get_mut(i) {
            *a = format!("{m_name}({})", passed.join(", "));
        }
    }
    let mut out: String = lines.iter().take(call_at).skip(tail).copied().collect();
    out.push_str(&format!("        {callee}({});\n", args.join(", ")));
    out.push_str(&rest);
    Some(ArgPrologues {
        body: out,
        gone,
        methods,
    })
}

/// Constructor body `body` whose `super(...)` or `this(...)` call, right in it, follows
/// groups `rT = vM & K;` `if (rT != 0) { vN = X; }` (a parameter given a value `X` when
/// bit `K` of `vM` is set, as Kotlin writes default arguments; comments in the `if`
/// dropped; `X` maybe through a temporary read once and a cast, `rU = Y; vN = (C) rU;`,
/// as `(C) Y`, `Y` grouped when not a name), each maybe with a copy `rC = vN;` somewhere
/// before the call that the call reads instead, with each group (and copy) left out and
/// its parameter read in the call as `(vM & K) != 0 ? X : vN`. Nothing else before the
/// call or after it reads `vN`, `rT` or sets `vM`; `X` reads no variable set anywhere.
/// An `X` that computes (a call, an operator) is evaluated in the call's argument instead
/// of before it: only when every other argument is a plain
/// value and the groups' parameters come in their order, so what runs keeps its order.
/// The text and the variables gone; None when there is no group. The `?:` takes the
/// parameter's own type when `X` is of another (a primitive one unboxing a null `vN`):
/// the compiler writing these boxes both sides of such a choice the same.
fn default_args(body: &str, params: &[String]) -> Option<(String, Vec<String>)> {
    defaults_with(body, params, true).or_else(|| defaults_with(body, params, false))
}

/// [`default_args`], groups whose value computes taken only when `computed`.
fn defaults_with(body: &str, params: &[String], computed: bool) -> Option<(String, Vec<String>)> {
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    let call_at = lines.iter().steps().position(|l| {
        let t = l.trim_start();
        (t.starts_with("super(") || t.starts_with("this(")) && l.len() - t.len() == 8
    })?;
    let call = lines.get(call_at)?.trim();
    if !call.ends_with(");") {
        return None;
    }
    let text_of = |from: usize, to: usize| -> String {
        lines
            .get(from..to)
            .map(|ls| ls.concat())
            .unwrap_or_default()
    };
    let rest = text_of(call_at + 1, lines.len());
    let word = |t: &str| {
        t.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && t.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
    };
    let string = |t: &str| {
        t.len() >= 2
            && t.starts_with('"')
            && t.ends_with('"')
            && !t
                .get(1..t.len() - 1)
                .is_some_and(|m| m.contains(['"', '\\']))
    };
    // A parameter or local (`vN`, `rN`): not a field, which a call could change.
    let register = |t: &str| is_temp(t) || params.iter().any(|p| p == t);
    let sets = |name: &str| sets_of(&lines, name);
    let mut gone_lines: Vec<usize> = Vec::new();
    let mut gone: Vec<String> = Vec::new();
    let mut swaps: Vec<(String, String)> = Vec::new();
    // A default value that computes: its order must hold.
    let mut computes = false;
    let mut k = 0;
    while k + 3 < call_at {
        let l0 = lines.get(k).copied().unwrap_or("");
        let group = (|| {
            let (t, mask) = l0
                .strip_prefix("        ")?
                .trim_end()
                .strip_suffix(';')?
                .split_once(" = ")?;
            let (m, bit) = mask.split_once(" & ")?;
            let bit_ok = bit.starts_with(|c: char| c.is_ascii_digit())
                && bit.bytes().all(|b| b.is_ascii_hexdigit() || b == b'x');
            if !is_temp(t) || !register(m) || !bit_ok {
                return None;
            }
            if lines.get(k + 1)?.trim_end() != format!("        if ({t} != 0) {{") {
                return None;
            }
            // Comments in it, then the value.
            let mut at = k + 2;
            while lines
                .get(at)
                .is_some_and(|l| l.starts_with("            //"))
            {
                at += 1;
            }
            let set = |i: usize| {
                lines
                    .get(i)?
                    .strip_prefix("            ")?
                    .trim_end()
                    .strip_suffix(';')?
                    .split_once(" = ")
            };
            let (mut n, mut x) = set(at)?;
            // The value through a temporary read once, maybe cast: `rU = Y; vN = (C) rU;`.
            let mut through: Option<String> = None;
            let mut value: String = x.to_string();
            if is_temp(n)
                && let Some((n2, x2)) = set(at + 1)
                && reads_of(body, n).len() == 2
            {
                // A cast of one type, or one through `Object` (see the check-cast).
                let one = |c: &str| {
                    c.starts_with('(')
                        && c.ends_with(") ")
                        && !c.get(1..).is_some_and(|i| i.contains('('))
                };
                let cast = x2.strip_suffix(n).filter(|c| {
                    c.is_empty() || one(c) || c.strip_suffix("(java.lang.Object) ").is_some_and(one)
                });
                if let Some(c) = cast {
                    through = Some(n.to_string());
                    // A cast binds tighter than an operator: a value not a name is
                    // grouped.
                    let name = x
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '$' | '.'));
                    value = if c.is_empty() || name {
                        format!("{c}{x}")
                    } else {
                        format!("{c}({x})")
                    };
                    (n, x) = (n2, x);
                    at += 1;
                }
            }
            if lines.get(at + 1)?.trim_end() != "        }" || !word(n) || n == m || is_temp(n) {
                return None;
            }
            // What it reads: set nowhere (nor by another group), no temporary, no
            // `this`; a plain value or one that computes.
            // A field read is plain only where nothing runs between.
            let plain = through.is_none()
                && ((plain_value(x)
                    && (!word(x) || register(x) || matches!(x, "true" | "false" | "null")))
                    || string(x));
            let names_ok = without_literals(x).is_some_and(|bare| {
                bare.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
                    .filter(|w| word(w))
                    .all(|w| w != "this" && w != "super" && (!register(w) || sets(w) == 0))
            });
            // No assignment inside it (`=`, `op=`, `++`, `--`).
            let assigns = without_literals(x).is_none_or(|bare| {
                bare.contains("++")
                    || bare.contains("--")
                    || bare.contains("<<=")
                    || bare.contains(">>=")
                    || bare
                        .replace("==", "")
                        .replace("!=", "")
                        .replace("<=", "")
                        .replace(">=", "")
                        .contains('=')
            });
            if !names_ok || x.contains("->") || assigns {
                return None;
            }
            Some((
                t.to_string(),
                m.to_string(),
                bit.to_string(),
                n.to_string(),
                value,
                !plain,
                at + 2,
                through,
            ))
        })();
        let Some((t, m, bit, n, x, computed_x, end, through)) = group.filter(|g| computed || !g.5)
        else {
            k += 1;
            continue;
        };
        // A copy of the parameter before the call, the call reading that instead.
        let copy = (end..call_at).find_map(|j| {
            let (c, v) = lines
                .get(j)?
                .strip_prefix("        ")?
                .trim_end()
                .strip_suffix(';')?
                .split_once(" = ")?;
            (v == n && is_temp(c) && reads_of(body, c).len() == 2 && !reads_of(call, c).is_empty())
                .then(|| (j, c.to_string()))
        });
        // `rT` read only by its `if`, `vN` set only here and read only by the call (or
        // its copy), `vM` never set.
        let between: String = (end..call_at)
            .filter(|j| copy.as_ref().is_none_or(|(c, _)| c != j))
            .filter_map(|j| lines.get(j).copied())
            .collect();
        if reads_of(body, &t).len() != 2
            || sets(&n) != 1
            || sets(&m) != 0
            || !reads_of(&between, &n).is_empty()
            || !reads_of(&rest, &n).is_empty()
            || (copy.is_some() && !reads_of(call, &n).is_empty())
            || swaps.iter().any(|(o, _)| *o == n || *o == m)
        {
            return None;
        }
        computes |= computed_x;
        gone_lines.extend(k..end);
        gone.push(t);
        gone.extend(through);
        let read = copy.as_ref().map_or_else(|| n.clone(), |(_, c)| c.clone());
        if let Some((j, c)) = copy {
            gone_lines.push(j);
            gone.push(c);
        }
        swaps.push((read, format!("({m} & {bit}) != 0 ? {x} : {n}")));
        k = end;
    }
    if swaps.is_empty() {
        return None;
    }
    // A value that computes runs in the call's argument: every other argument plain and
    // the groups' parameters in their order (each read once, a whole argument).
    if computes {
        // A register or a literal: reading it is the same before and after the value.
        let still_value = |b: &str| {
            register(b)
                || string(b)
                || matches!(b, "null" | "true" | "false" | "this")
                || (plain_value(b)
                    && b.trim_start_matches('-')
                        .starts_with(|c: char| c.is_ascii_digit()))
        };
        // Nothing runs between the first group and the call but copies of those into
        // registers, and comments.
        let first = gone_lines.iter().min().copied().unwrap_or(call_at);
        let still = (first..call_at)
            .filter(|j| !gone_lines.contains(j))
            .filter_map(|j| lines.get(j))
            .all(|l| {
                let t = l.trim();
                t.is_empty()
                    || t.starts_with("//")
                    || t.strip_suffix(';')
                        .and_then(|e| e.split_once(" = "))
                        .is_some_and(|(a, b)| register(a) && still_value(b))
            });
        if !still {
            return None;
        }
        let open = call.find('(')?;
        let args = split_args(call.get(open + 1..call.len().checked_sub(2)?)?)?;
        let mut next = 0;
        for a in &args {
            let a = a.trim();
            if let Some(i) = swaps.iter().position(|(n, _)| n == a) {
                if i < next {
                    return None;
                }
                next = i + 1;
            } else if !still_value(a) {
                return None;
            }
        }
        if swaps.iter().any(|(n, _)| reads_of(call, n).len() != 1) || next == 0 {
            return None;
        }
    }
    let mut call_text = call.to_string();
    for (n, e) in &swaps {
        for p in reads_of(&call_text, n).into_iter().rev() {
            let before = call_text.get(..p)?.trim_end().chars().next_back();
            let after = call_text.get(p + n.len()..)?.trim_start().chars().next();
            let whole = matches!(before, Some('(' | ',')) && matches!(after, Some(')' | ','));
            let text = if whole { e.clone() } else { format!("({e})") };
            call_text.replace_range(p..p + n.len(), &text);
        }
    }
    let mut out = String::with_capacity(body.len() + 64);
    for (j, l) in steps(lines.iter().enumerate()) {
        if j == call_at {
            out.push_str(&format!("        {call_text}\n"));
        } else if !gone_lines.contains(&j) {
            out.push_str(l);
        }
    }
    Some((out, gone))
}

/// Body `body` (declarations `head`) with a local declared of type `own` (the class as
/// written, no type variable in scope), set once, to `this` (a statement alone), and
/// nowhere else (not in `head` past its declaration), read as `this` and its setting
/// left out: `this` is the same object everywhere, of the same type. The text and the
/// local; None when there is none.
fn this_alias(body: &str, head: &str, own: &str) -> Option<(String, String)> {
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let lines: Vec<&str> = body.lines().collect();
    let heads: Vec<&str> = head.lines().collect();
    let name = heads.iter().find_map(|l| {
        let n = l
            .strip_prefix("        ")?
            .strip_suffix(';')?
            .strip_prefix(own)?
            .strip_prefix(' ')?;
        (is_temp(n)
            && heads.iter().filter(|h| mentions(h, n)).count() == 1
            && sets_of(&lines, n) == 1
            && lines
                .iter()
                .steps()
                .any(|l| l.trim() == format!("{n} = this;")))
        .then_some(n)
    })?;
    let set = format!("{name} = this;");
    let mut out = String::with_capacity(body.len());
    for l in body.split_inclusive('\n') {
        if l.trim() == set {
            continue;
        }
        out.push_str(&outside_literals(l, name, "this", ident));
    }
    Some((out, name.to_string()))
}

/// Text `text` with one labeled block `L: { ... }` that ends in `return`, `throw` or a `break` or
/// `continue` of another label, and that only catches `catch (T x) { v = x; break L; }` leave (up
/// to 8, the same `v`; the statements copied into each), followed by statements to the end of the
/// enclosing block ending in `throw v;` (`v` read nowhere else, `x` not named there), written with
/// those statements in the catch in place of the two, ending in `throw x;`: rethrowing the caught
/// exception itself, a compiler sees it throws only what the `try` may (not any `Throwable`). The
/// text and `v`; None when there is none.
fn rethrow_in_catch(text: &str) -> Option<(String, String)> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let ind = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let quiet = |l: &str| {
        let t = l.trim();
        t.is_empty()
            || t.starts_with("//")
            || (t.starts_with("/*")
                && t.ends_with("*/")
                && t.find("*/").is_some_and(|e| e + 2 == t.len()))
    };
    let line = |k: usize| lines.get(k).copied().unwrap_or("");
    for (i, open) in steps(lines.iter().enumerate()) {
        let t = open.trim();
        if !is_label_open(t) {
            continue;
        }
        let (Some(label), base) = (t.strip_suffix(": {"), ind(open)) else {
            continue;
        };
        // Its closing brace: the first line after it not deeper.
        let Some(j) = (i + 1..lines.len())
            .steps()
            .find(|&k| !line(k).trim().is_empty() && ind(line(k)) <= base)
        else {
            continue;
        };
        if line(j).trim_end() != format!("{}}}", " ".repeat(base)) {
            continue;
        }
        // It cannot complete normally.
        if !ends_abruptly(&lines, i + 1, j, base + 4, &[label]) {
            continue;
        }
        // Its `break L;`s, each a line of its own, each the end of a
        // `catch (T x) { v = x; break L; }` setting the same `v`.
        let brk = format!("break {label};");
        let inner: String = (i + 1..j).map(line).collect();
        let ks: Vec<usize> = (i + 1..j).filter(|&k| line(k).trim() == brk).collect();
        if ks.is_empty() || ks.len() > 8 || inner.matches(&brk).count() != ks.len() {
            continue;
        }
        let mut catches: Vec<(usize, usize, &str)> = Vec::new();
        let mut var: Option<&str> = None;
        let mut ok = true;
        for &k in &ks {
            let found = (|| {
                let c = ind(line(k)).checked_sub(4)?;
                let set = line(k.checked_sub(1)?);
                let catch = line(k.checked_sub(2)?);
                let after = line(k + 1);
                if ind(catch) != c
                    || ind(set) != c + 4
                    || ind(after) != c
                    || !after.trim().starts_with('}')
                {
                    return None;
                }
                let x = catch
                    .trim()
                    .strip_prefix("} catch (")
                    .and_then(|r| r.strip_suffix(") {"))
                    .and_then(|r| r.rsplit(' ').next())?;
                let (v, rhs) = set.trim().split_once(" = ")?;
                if rhs != format!("{x};") || !is_temp(v) {
                    return None;
                }
                // Not inside another `try` or a `synchronized` block in the block (it
                // would catch what the statements moved throw, or hold its lock while
                // they run): the opening line of each block holding the catch, between.
                let inside_try = (base + 4..c).step_by(4).any(|d| {
                    (i + 1..k.saturating_sub(2))
                        .rev()
                        .map(line)
                        .find(|l| !l.trim().is_empty() && ind(l) == d)
                        .is_some_and(|l| {
                            let t = l.trim();
                            // A lock held there would be held by them too.
                            t == "try {" || t.starts_with("synchronized (")
                        })
                });
                (!inside_try).then_some((c, x, v))
            })();
            match found {
                Some((c, x, v)) if var.is_none_or(|w| w == v) => {
                    var = Some(v);
                    catches.push((k, c, x));
                }
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        let Some(v) = var.filter(|_| ok) else {
            continue;
        };
        // The statements after it, to the end of the enclosing block.
        let end = (j + 1..lines.len())
            .steps()
            .find(|&k| !line(k).trim().is_empty() && ind(line(k)) < base)
            .unwrap_or(lines.len());
        let tail: Vec<&str> = (j + 1..end).map(line).collect();
        let Some(throw_at) = tail.iter().rposition(|l| !quiet(l)) else {
            continue;
        };
        if !spend(tail.len() / 32 + 1) {
            return None;
        }
        let tail_text: String = tail.concat();
        // Copied into each catch: not too much of it.
        if catches.len() > 1 && tail.iter().filter(|l| !quiet(l)).count() > 40 {
            continue;
        }
        if tail.get(throw_at).map(|l| l.trim_end())
            != Some(&format!("{}throw {v};", " ".repeat(base)))
            || reads_of(text, v).len() != catches.len() + 1
            || catches.iter().any(|&(_, _, x)| !reads_of(&tail_text, x).is_empty())
            // A `break` or `continue` without a label would leave a loop or `switch` there.
            || tail.iter().steps().any(|l| {
                let t = l.trim();
                t == "break;"
                    || t == "continue;"
                    || t.ends_with(" break;")
                    || t.ends_with(" continue;")
            })
        {
            continue;
        }
        let mut out = String::with_capacity(text.len() + tail_text.len() * catches.len());
        let mut at = 0;
        for &(k, c, x) in &catches {
            out.extend((at..k - 1).map(line));
            let pad = " ".repeat(c + 4 - base.min(c + 4));
            for (n, l) in steps(tail.iter().enumerate()) {
                if l.trim().is_empty() {
                    out.push_str(l);
                } else if n == throw_at {
                    out.push_str(&format!("{}{pad}throw {x};\n", " ".repeat(base)));
                } else {
                    out.push_str(&pad);
                    out.push_str(l);
                }
            }
            at = k + 1;
        }
        out.extend((at..=j).map(line));
        out.extend((end..lines.len()).map(line));
        return Some((out, v.to_string()));
    }
    None
}

/// Head text `head` without the declarations (`T v;`) and entry copies (`v = x;`) of
/// variables `gone`.
fn without_vars(head: &str, gone: &[String]) -> String {
    head.lines()
        .filter(|l| {
            let name = match l.split_once(" = ") {
                Some((lhs, _)) => lhs.trim(),
                None => l
                    .trim_end()
                    .strip_suffix(';')
                    .and_then(|d| d.rsplit(' ').next())
                    .unwrap_or(""),
            };
            !gone.iter().any(|g| g == name)
        })
        .map(|l| format!("{l}\n"))
        .collect()
}

/// The texts of `text` each with one `try` holding only `throw t;` (`t` a temporary;
/// maybe after a lock's release, `monitor_exit(y);`) put around what it follows in its
/// block back to a labeled block taking a lock (`L: { .. monitor_enter(x); .. }`, then
/// lines releasing it: `monitor_exit(x);` or a loop retrying that, the `try` maybe last
/// in that loop, its catches then out of it): `try { L: { .. } ..; throw t; } catch ..`.
/// The lock maybe taken
/// last in a `try` right before the block with the same catches (the same statements,
/// but for their parameters' names): taken first in the block instead, its exceptions
/// going to them as before (that `try` gone when nothing else is in it). The same runs:
/// what in there may throw what those catches take is in a `try` whose catches take
/// any exception or all those types (it takes it first), and the rest throws nothing
/// they take: with catches only of checked types (`checked`), no call or `throw`; else
/// nothing at all (an assignment, test or return of variables and literals, a jump, a
/// release). Empty when there is none.
fn rethrow_wrapped(text: &str, checked: &dyn Fn(&str) -> bool) -> Vec<String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let ind = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let quiet = |l: &str| {
        let t = l.trim();
        t.is_empty()
            || t.starts_with("//")
            || (t.starts_with("/*") && t.find("*/").is_some_and(|e| e + 2 == t.len()))
    };
    let line = |k: usize| lines.get(k).copied().unwrap_or("");
    let next = |from: usize| (from..lines.len()).steps().find(|&q| !quiet(line(q)));
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    // The types the catches of the `try` opening at `p` take (each `|` part), their
    // lines with the parameters named alike, the line of the first catch and the one
    // closing the last; None when they are not written so.
    type Catches<'t> = (Vec<&'t str>, Vec<String>, usize, usize);
    let catches = |p: usize| -> Option<Catches<'_>> {
        let c = ind(line(p));
        let first = (p + 1..lines.len())
            .steps()
            .find(|&q| !quiet(line(q)) && ind(line(q)) <= c)?;
        let mut at = first;
        let mut types = Vec::new();
        let mut text = Vec::new();
        for _ in steps(0..64) {
            let l = line(at);
            if ind(l) != c {
                return None;
            }
            let t = l.trim();
            if t == "}" {
                text.push(t.to_string());
                return (!types.is_empty()).then_some((types, text, first, at));
            }
            let (list, e) = t
                .strip_prefix("} catch (")?
                .strip_suffix(") {")?
                .rsplit_once(' ')?;
            types.extend(list.split(" | "));
            let to = (at + 1..lines.len())
                .steps()
                .find(|&q| !quiet(line(q)) && ind(line(q)) <= c)?;
            text.extend(
                (at..to)
                    .map(line)
                    .filter(|l| !quiet(l))
                    .map(|l| outside_literals(l.trim(), e, "\u{0}e", ident)),
            );
            at = to;
        }
        None
    };
    // A plain operand: a variable or a literal.
    let plain = |w: &str| {
        let w = w.trim();
        !w.is_empty()
            && w.chars()
                .all(|c| ident(c) || c == ' ' || "!=<>&|".contains(c))
            && !w.contains("new ")
    };
    // A line throwing nothing.
    // A jump of no value or a plain one.
    let jump_of = |t: &str| {
        ["break", "continue", "return"].iter().any(|w| {
            t.strip_prefix(w)
                .and_then(|r| r.strip_suffix(';'))
                .is_some_and(|r| r.is_empty() || (r.starts_with(' ') && plain(r)))
        })
    };
    // A one-line `if (c) s;`: its condition and statement.
    fn one_line(t: &str) -> Option<(&str, &str)> {
        t.strip_prefix("if (")
            .filter(|r| !r.ends_with('{'))
            .and_then(|r| r.rsplit_once(") "))
    }
    let throws_nothing = |t: &str| {
        let jump = jump_of(t) || one_line(t).is_some_and(|(c, j)| plain(c) && jump_of(j));
        let test = t
            .strip_prefix("if (")
            .or_else(|| t.strip_prefix("} else if ("))
            .and_then(|r| r.strip_suffix(") {"))
            .is_some_and(plain);
        let set = t
            .strip_suffix(';')
            .and_then(|r| r.split_once(" = "))
            .is_some_and(|(l, r)| !l.is_empty() && l.chars().all(ident) && plain(r));
        jump || test
            || set
            || matches!(t, "}" | "} else {" | "try {" | "while (true) {")
            || t.ends_with(": while (true) {")
            || is_label_open(t)
            || t.starts_with("} catch (")
            || (t.starts_with("monitor_exit(") && t.ends_with(");"))
    };
    // A line throwing no checked exception (no call, no `throw`).
    let throws_unchecked = |t: &str| {
        let header = t
            .strip_prefix("if (")
            .or_else(|| t.strip_prefix("} else if ("))
            .and_then(|r| r.strip_suffix(") {"));
        if let Some(cond) = header {
            return !cond.contains('(');
        }
        if let Some((cond, then)) = one_line(t) {
            return !cond.contains('(') && !then.contains('(') && !then.starts_with("throw ");
        }
        !t.starts_with("throw ")
            && (!t.contains('(')
                || (t.starts_with("monitor_") && t.ends_with(");"))
                || t.starts_with("} catch (")
                || t == "while (true) {"
                || t.ends_with(": while (true) {"))
    };
    // Whether each catch from line `first` to the closing one `close`, at indentation
    // `c`, cannot complete normally.
    let leaves_all = |first: usize, close: usize, c: usize| {
        let heads: Vec<usize> = (first..close)
            .filter(|&k| ind(line(k)) == c && line(k).trim().starts_with("} catch ("))
            .collect();
        heads.iter().enumerate().all(|(n, &h)| {
            let to = heads.get(n + 1).copied().unwrap_or(close);
            ends_abruptly(&lines, h + 1, to, c + 4, &[])
        })
    };
    let mut found = Vec::new();
    for (p, open) in steps(lines.iter().enumerate()) {
        if found.len() >= 16 {
            break;
        }
        let bp = ind(open);
        if open.trim() != "try {" {
            continue;
        }
        let Some(mut q) = next(p + 1) else {
            continue;
        };
        // A release first, in it too.
        let t = line(q).trim();
        if ind(line(q)) == bp + 4 && t.starts_with("monitor_exit(") && t.ends_with(");") {
            match next(q + 1) {
                Some(n) => q = n,
                None => continue,
            }
        }
        let rethrow = line(q)
            .trim()
            .strip_prefix("throw ")
            .and_then(|r| r.strip_suffix(';'));
        if ind(line(q)) != bp + 4 || !rethrow.is_some_and(is_temp) {
            continue;
        }
        let Some((outer, outer_text, first, close_b)) = catches(p) else {
            continue;
        };
        if next(q + 1) != Some(first) {
            continue;
        }
        // Last in the loop retrying the release (its catches then out of it), or not.
        let in_loop = (|| {
            let w = (0..p)
                .rev()
                .steps()
                .find(|&k| !quiet(line(k)) && ind(line(k)) < bp)?;
            let t = line(w).trim();
            let c = next(close_b + 1)?;
            let looped = ind(line(w)) + 4 == bp
                && (t == "while (true) {" || t.ends_with(": while (true) {"))
                && ind(line(c)) + 4 == bp
                && line(c).trim() == "}";
            // Each catch leaving, by no jump of the loop (they go out of it).
            let label = t.strip_suffix(": while (true) {");
            // (A jump maybe after a `case` label on its line.)
            let jumps = |t: &str, j: &str| t == j || t.ends_with(&format!(" {j}"));
            let loop_jump = (first..close_b).steps().any(|k| {
                let t = line(k).trim();
                jumps(t, "break;")
                    || jumps(t, "continue;")
                    || label.is_some_and(|l| {
                        jumps(t, &format!("break {l};")) || jumps(t, &format!("continue {l};"))
                    })
            });
            (looped && leaves_all(first, close_b, bp) && !loop_jump).then_some((w, c))
        })();
        let b = match in_loop {
            Some(_) => bp - 4,
            None => bp,
        };
        let only_checked = outer.iter().all(|t| checked(t));
        // Back to the labeled block taking the lock, through the lines releasing it.
        let mut start = None;
        for k in steps((0..in_loop.map_or(p, |(w, _)| w + 1)).rev()) {
            let l = line(k);
            if quiet(l) || ind(l) > b {
                continue;
            }
            let t = l.trim();
            if ind(l) < b {
                break;
            }
            if is_label_open(t) {
                start = Some(k);
                break;
            }
            let release = t.starts_with("monitor_exit(") && t.ends_with(");");
            if !(t == "}" || t == "while (true) {" || t.ends_with(": while (true) {") || release) {
                break;
            }
        }
        let Some(i) = start else {
            continue;
        };
        // The lock taken last in a `try` right before, with the same catches.
        let moved = (|| {
            let close = (0..i).rev().steps().find(|&k| !quiet(line(k)))?;
            if ind(line(close)) != b || line(close).trim() != "}" {
                return None;
            }
            let a = (0..close)
                .rev()
                .steps()
                .find(|&k| !quiet(line(k)) && ind(line(k)) <= b && line(k).trim() == "try {")?;
            let (_, a_text, a_first, a_close) = catches(a)?;
            // Right before the block: its last line the one before it; each catch leaving
            // (none reaches the block, which then holds the lock).
            if a_close != close || !leaves_all(a_first, a_close, b) {
                return None;
            }
            let enter = (a + 1..a_first).rev().steps().find(|&k| !quiet(line(k)))?;
            let e = line(enter).trim();
            let takes = ind(line(enter)) == b + 4
                && e.starts_with("monitor_enter(")
                && e.ends_with(");")
                && (a + 1..a_first)
                    .steps()
                    .all(|k| ind(line(k)) > b || quiet(line(k)));
            // Nothing else in it: it goes.
            let alone = (a + 1..enter).steps().all(|k| quiet(line(k)));
            (takes && a_text == outer_text).then_some((a, enter, close, alone))
        })();
        if moved.is_none()
            && !(i + 1..p)
                .steps()
                .any(|k| ind(line(k)) == b + 4 && line(k).trim().starts_with("monitor_enter("))
        {
            continue;
        }
        // A `try` taking first what those catches take.
        let takes_first = |h: usize| {
            catches(h).is_some_and(|(inner, _, _, _)| {
                inner.contains(&"java.lang.Throwable") || outer.iter().all(|t| inner.contains(t))
            })
        };
        let harmless = |t: &str| {
            if only_checked {
                throws_unchecked(t)
            } else {
                throws_nothing(t)
            }
        };
        let safe = (i + 1..p).steps().all(|k| {
            let l = line(k);
            if quiet(l) || ind(l) <= b {
                return quiet(l) || harmless(l.trim());
            }
            // The innermost `try` holding it that takes them first, outward.
            let covered = (b + 4..ind(l)).step_by(4).rev().any(|lv| {
                (i + 1..k)
                    .rev()
                    .steps()
                    .find(|&h| !quiet(line(h)) && ind(line(h)) <= lv)
                    .filter(|&h| ind(line(h)) == lv && line(h).trim() == "try {")
                    .is_some_and(takes_first)
            });
            covered || harmless(l.trim())
        });
        if !safe {
            continue;
        }
        let pad = " ".repeat(b);
        let mut out = String::with_capacity(text.len() + (p - i) * 4 + 8);
        for (k, l) in steps(lines.iter().enumerate()) {
            if let Some((a, enter, close, alone)) = moved
                && (k == enter || (alone && (a..=close).contains(&k)))
            {
                continue;
            }
            if k == i {
                out.push_str(&format!("{pad}try {{\n"));
            }
            if k == p {
                continue;
            }
            // In the loop: its end, then the catches out of it.
            if let Some((_, c)) = in_loop {
                if k == c {
                    continue;
                }
                if k == first {
                    out.push_str("    ");
                    out.push_str(line(c));
                }
                if (first..=close_b).contains(&k) {
                    out.push_str(l.get(4.min(ind(l))..).unwrap_or(l));
                    continue;
                }
            }
            if (i..p).contains(&k) && !l.trim().is_empty() {
                out.push_str("    ");
            }
            out.push_str(l);
            if k == i
                && let Some((_, enter, _, _)) = moved
            {
                out.push_str(&format!("{pad}        {}\n", line(enter).trim()));
            }
        }
        found.push(out);
    }
    found
}

/// Text `text` with one copy `u = t;` (or `T u = t;`) of a temporary right before a
/// lock's release and `throw u;`, `u` a temporary read nowhere else, written as
/// `throw t;`: nothing between sets `t`. Also first in the loop retrying the release
/// (`while (true) { u = t; try { release } catch (.. e) { t = e; continue; } break; }
/// throw u;`): `t` is set only to go round again, where `u` is set anew. The text and
/// `u`; None when there is none.
fn rethrow_copy(text: &str) -> Option<(String, String)> {
    if !spend_text(text) {
        return None;
    }
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let quiet = |l: &str| {
        let t = l.trim();
        t.is_empty()
            || t.starts_with("//")
            || (t.starts_with("/*") && t.find("*/").is_some_and(|e| e + 2 == t.len()))
    };
    let line = |k: usize| lines.get(k).copied().unwrap_or("");
    let next = |k: usize| (k..lines.len()).steps().find(|&q| !quiet(line(q)));
    for (k, l) in steps(lines.iter().enumerate()) {
        let t = l.trim();
        let Some((u, v)) = t.strip_suffix(';').and_then(|r| r.split_once(" = ")) else {
            continue;
        };
        let u = u.strip_prefix("java.lang.Throwable ").unwrap_or(u);
        if !is_temp(u) || !is_temp(v) || u == v {
            continue;
        }
        let release = |l: &str| {
            let t = l.trim();
            t.starts_with("monitor_exit(") && t.ends_with(");")
        };
        // The loop's label, when the copy opens a loop retrying the release.
        let looped = (0..k)
            .rev()
            .steps()
            .find(|&q| !quiet(line(q)))
            .map(|q| line(q).trim())
            .and_then(|w| {
                if w == "while (true) {" {
                    Some(None)
                } else {
                    w.strip_suffix(": while (true) {").map(Some)
                }
            });
        let h = match looped {
            None => {
                let Some(e) = next(k + 1) else {
                    continue;
                };
                if !release(line(e)) {
                    continue;
                }
                next(e + 1)
            }
            Some(label) => (|| {
                let mut at = k;
                let mut step = || {
                    at = next(at + 1)?;
                    Some(line(at).trim())
                };
                let (again, out) = match label {
                    Some(c) => (format!("continue {c};"), format!("break {c};")),
                    None => ("continue;".to_string(), "break;".to_string()),
                };
                (step()? == "try {").then_some(())?;
                release(step()?).then_some(())?;
                let e = step()?
                    .strip_prefix("} catch (java.lang.Throwable ")?
                    .strip_suffix(") {")?
                    .to_string();
                (step()? == format!("{v} = {e};")).then_some(())?;
                (step()? == again).then_some(())?;
                (step()? == "}").then_some(())?;
                (step()? == out).then_some(())?;
                (step()? == "}").then_some(())?;
                next(at + 1)
            })(),
        };
        let Some(h) = h else {
            continue;
        };
        if line(h).trim() != format!("throw {u};") || reads_of(text, u).len() != 2 {
            continue;
        }
        if !spend_text(text) {
            return None;
        }
        let mut out = String::with_capacity(text.len());
        for (q, x) in lines.iter().enumerate() {
            if q == k {
                continue;
            }
            if q == h {
                out.push_str(&x.replace(&format!("throw {u};"), &format!("throw {v};")));
            } else {
                out.push_str(x);
            }
        }
        return Some((out, u.to_string()));
    }
    None
}

/// Text `text` with one `try` that is a statement of another `try` with the same
/// catches (the same statements, but for their parameters' names), each leaving by a
/// jump and throwing nothing, written as its statements: what they throw that the
/// catches take is taken by the same statements, at no other place for them (they leave),
/// and what they do not take goes on out of both. None when there is none.
fn redundant_try(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let ind = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let quiet = |l: &str| {
        let t = l.trim();
        t.is_empty()
            || t.starts_with("//")
            || (t.starts_with("/*") && t.find("*/").is_some_and(|e| e + 2 == t.len()))
    };
    let line = |k: usize| lines.get(k).copied().unwrap_or("");
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let plain = |w: &str| !w.is_empty() && w.chars().all(ident);
    // The catches of the `try` at `p`: their lines with the parameters named alike, the
    // first catch's line and the closing one; each throwing nothing and leaving.
    let catches = |p: usize| -> Option<(Vec<String>, usize, usize)> {
        let c = ind(line(p));
        let first = (p + 1..lines.len())
            .steps()
            .find(|&q| !quiet(line(q)) && ind(line(q)) <= c)?;
        let mut at = first;
        let mut text = Vec::new();
        for _ in steps(0..64) {
            let l = line(at);
            if ind(l) != c {
                return None;
            }
            let t = l.trim();
            if t == "}" {
                return (!text.is_empty()).then_some((text, first, at));
            }
            let (_, e) = t
                .strip_prefix("} catch (")?
                .strip_suffix(") {")?
                .rsplit_once(' ')?;
            let to = (at + 1..lines.len())
                .steps()
                .find(|&q| !quiet(line(q)) && ind(line(q)) <= c)?;
            // `v = e;` and a jump.
            let body: Vec<&str> = (at + 1..to)
                .map(line)
                .filter(|l| !quiet(l))
                .map(str::trim)
                .collect();
            let sets = |l: &&str| {
                l.strip_suffix(';')
                    .and_then(|r| r.split_once(" = "))
                    .is_some_and(|(v, w)| plain(v) && plain(w))
            };
            let jump = |l: &str| {
                ["break ", "continue "].iter().any(|w| {
                    l.strip_prefix(w)
                        .and_then(|r| r.strip_suffix(';'))
                        .is_some_and(plain)
                }) || l == "return;"
            };
            let (last, init) = body.split_last()?;
            if !(jump(last) && init.iter().all(sets)) {
                return None;
            }
            text.push(outside_literals(t, e, "\u{0}e", ident));
            text.extend(body.iter().map(|l| outside_literals(l, e, "\u{0}e", ident)));
            at = to;
        }
        None
    };
    for (k, l) in steps(lines.iter().enumerate()) {
        if l.trim() != "try {" {
            continue;
        }
        let c = ind(l);
        // A statement of a `try`'s statements.
        let Some(h) = (0..k)
            .rev()
            .steps()
            .find(|&q| !quiet(line(q)) && ind(line(q)) < c)
        else {
            continue;
        };
        if ind(line(h)) + 4 != c || line(h).trim() != "try {" {
            continue;
        }
        let (Some((inner, first, close)), Some((outer, outer_first, _))) = (catches(k), catches(h))
        else {
            continue;
        };
        if inner != outer || close >= outer_first {
            continue;
        }
        let mut out = String::with_capacity(text.len());
        for (q, x) in steps(lines.iter().enumerate()) {
            if q == k || (first..=close).contains(&q) {
                continue;
            }
            if (k + 1..first).contains(&q) {
                out.push_str(x.get(4.min(ind(x))..).unwrap_or(x));
            } else {
                out.push_str(x);
            }
        }
        return Some(out);
    }
    None
}

/// Text `text` with one `monitor_enter(x);` last in a `try`'s statements written after
/// the `try` instead (first in a labeled block opening right after it): none of the
/// `try`'s catches takes what taking a lock throws (a `NullPointerException` for a null
/// `x`; a catch of another type than it and its superclasses), so it leaves through
/// what the `try` is in, as before, and each catch leaves (it cannot complete normally),
/// so what follows the `try` runs only after its statements, as the lock's taking does.
/// None when there is none.
fn enter_after_try(text: &str, checked: &dyn Fn(&str) -> bool) -> Option<String> {
    const CATCHES_NPE: [&str; 4] = [
        "java.lang.Throwable",
        "java.lang.Exception",
        "java.lang.RuntimeException",
        "java.lang.NullPointerException",
    ];
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let ind = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let quiet = |l: &str| {
        let t = l.trim();
        t.is_empty()
            || t.starts_with("//")
            || (t.starts_with("/*") && t.find("*/").is_some_and(|e| e + 2 == t.len()))
    };
    let line = |k: usize| lines.get(k).copied().unwrap_or("");
    for (k, l) in steps(lines.iter().enumerate()) {
        if !(l.trim().starts_with("monitor_enter(") && l.trim().ends_with(");")) {
            continue;
        }
        let Some(t) = ind(l).checked_sub(4) else {
            continue;
        };
        // Last in the `try`'s statements.
        let Some(n) = (k + 1..lines.len()).steps().find(|&q| !quiet(line(q))) else {
            continue;
        };
        if ind(line(n)) != t || !line(n).trim().starts_with("} catch (") {
            continue;
        }
        let Some(h) = (0..k)
            .rev()
            .steps()
            .find(|&q| !quiet(line(q)) && ind(line(q)) <= t)
        else {
            continue;
        };
        if ind(line(h)) != t || line(h).trim() != "try {" {
            continue;
        }
        // The catches: each of a type not taking it, each leaving.
        let mut at = n;
        let mut close = None;
        for _ in steps(0..64) {
            let head = line(at).trim();
            let Some(ty) = head
                .strip_prefix("} catch (")
                .and_then(|r| r.strip_suffix(") {"))
                .and_then(|r| r.rsplit_once(' '))
                .map(|(ty, _)| ty)
            else {
                break;
            };
            let Some(next) = (at + 1..lines.len())
                .steps()
                .find(|&q| !quiet(line(q)) && ind(line(q)) <= t)
            else {
                break;
            };
            if ind(line(next)) != t
                || ty.contains('|')
                || !checked(ty)
                || CATCHES_NPE
                    .iter()
                    .any(|c| *c == ty || c.rsplit('.').next() == ty.rsplit('.').next())
                || !ends_abruptly(&lines, at + 1, next, t + 4, &[])
            {
                break;
            }
            if line(next).trim() == "}" {
                close = Some(next);
                break;
            }
            at = next;
        }
        let Some(close) = close else {
            continue;
        };
        let pad = " ".repeat(t);
        let enter = format!("{}\n", l.trim());
        // A labeled block right after: the lock taken first in it.
        let label = (close + 1..lines.len())
            .steps()
            .find(|&q| !quiet(line(q)))
            .filter(|&q| ind(line(q)) == t && is_label_open(line(q).trim()));
        let mut out = String::with_capacity(text.len());
        for (q, x) in steps(lines.iter().enumerate()) {
            if q == k {
                continue;
            }
            out.push_str(x);
            if Some(q) == label {
                out.push_str(&format!("{pad}    {enter}"));
            } else if q == close && label.is_none() {
                out.push_str(&format!("{pad}{enter}"));
            }
        }
        return Some(out);
    }
    None
}

/// Text `text` with one labeled block `L: { pre; monitor_enter(x); body }` ending in
/// `return`, `throw` or a `break`/`continue` of another label, whose body is left only
/// by `catch (java.lang.Throwable e) { t = e; break L; }` around statements (each its
/// `try`'s one catch) and by `monitor_exit(x);`, the block followed to the end of the
/// enclosing block by the lock's release and `throw t;` (`monitor_exit(x); throw t;`, or
/// the release retried in a loop), written `pre; synchronized (x) { body }` with what
/// follows the body's last release right in it after the block. The others must be
/// followed by leaving (`return` of a variable or literal, `throw` of a variable, a
/// `break`/`continue` of another label): the block releases the lock there. `x` is a
/// variable (or `this`, or a class literal) the body does not set, and `t` is read
/// nowhere else. Statements in the body outside those catches are ones the code's
/// try ranges leave out as unable to throw. The text and `t`; None when there is none.
fn synchronized_block(text: &str) -> Option<(String, String)> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let ind = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let quiet = |l: &str| {
        let t = l.trim();
        t.is_empty()
            || t.starts_with("//")
            || (t.starts_with("/*")
                && t.ends_with("*/")
                && t.find("*/").is_some_and(|e| e + 2 == t.len()))
    };
    let line = |k: usize| lines.get(k).copied().unwrap_or("");
    let name = |w: &str| {
        !w.is_empty()
            && w.chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
    };
    let pure = |w: &str| {
        name(w)
            || w.strip_prefix('-').is_some_and(|d| {
                !d.is_empty() && d.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
            })
    };
    for (i, open) in steps(lines.iter().enumerate()) {
        let t = open.trim();
        if !is_label_open(t) {
            continue;
        }
        let (Some(label), b) = (t.strip_suffix(": {"), ind(open)) else {
            continue;
        };
        let Some(j) = (i + 1..lines.len())
            .steps()
            .find(|&k| !line(k).trim().is_empty() && ind(line(k)) <= b)
        else {
            continue;
        };
        if line(j).trim_end() != format!("{}}}", " ".repeat(b)) {
            continue;
        }
        // The lock taken right in the block, by a variable, `this` or a class literal.
        let Some(m) = (i + 1..j)
            .steps()
            .find(|&k| ind(line(k)) == b + 4 && line(k).trim().starts_with("monitor_enter("))
        else {
            continue;
        };
        let Some(x) = line(m)
            .trim()
            .strip_prefix("monitor_enter(")
            .and_then(|r| r.strip_suffix(");"))
        else {
            continue;
        };
        let class_literal = x
            .strip_suffix(".class")
            .is_some_and(|c| !c.is_empty() && c.split('.').all(name));
        if !(name(x) || class_literal) {
            continue;
        }
        // The innermost lock first; nothing else in the body takes one, and another's
        // release only after this one's last (below).
        let exit = format!("monitor_exit({x});");
        if (i + 1..j)
            .steps()
            .any(|k| k != m && line(k).contains("monitor_enter("))
        {
            continue;
        }
        let others: Vec<usize> = (i + 1..j)
            .filter(|&k| line(k).contains("monitor_exit(") && line(k).trim() != exit)
            .collect();
        // The body does not set the lock's variable.
        let set_x = format!("{x} = ");
        if (m + 1..j)
            .steps()
            .any(|k| line(k).trim().starts_with(&set_x))
        {
            continue;
        }
        let leaves = |s: &str, own: &str| {
            s == "return;"
                || s.starts_with("return ")
                || s.starts_with("throw ")
                || ((s.starts_with("break ") || s.starts_with("continue "))
                    && s.rsplit(' ').next() != Some(&format!("{own};")))
        };
        // What follows, to the end of the enclosing block: the release and `throw t;`.
        let end = (j + 1..lines.len())
            .steps()
            .find(|&k| !line(k).trim().is_empty() && ind(line(k)) < b)
            .unwrap_or(lines.len());
        let tail: Vec<&str> = (j + 1..end)
            .map(line)
            .filter(|l| !quiet(l))
            .map(str::trim)
            .collect();
        // `throw t;` last, or last in the loop retrying the release that ends it.
        let thrown_at = if tail.last() == Some(&"}") {
            tail.len().checked_sub(2)
        } else {
            tail.len().checked_sub(1)
        };
        let Some(rt) = thrown_at
            .and_then(|k| tail.get(k))
            .and_then(|l| l.strip_prefix("throw "))
            .and_then(|r| r.strip_suffix(';'))
        else {
            continue;
        };
        if !is_temp(rt) {
            continue;
        }
        let throw_t = format!("throw {rt};");
        let plain = tail.as_slice() == [exit.as_str(), throw_t.as_str()];
        let retried = match tail.as_slice() {
            [w, tr, ex, ca, set, cont, close, brk, close2, th] => {
                let c = w.strip_suffix(": while (true) {");
                let e = ca
                    .strip_prefix("} catch (java.lang.Throwable ")
                    .and_then(|r| r.strip_suffix(") {"));
                c.is_some_and(|c| {
                    e.is_some_and(|e| {
                        *tr == "try {"
                            && *ex == exit
                            && *set == format!("{rt} = {e};")
                            && *cont == format!("continue {c};")
                            && *close == "}"
                            && *brk == format!("break {c};")
                            && *close2 == "}"
                            && *th == throw_t
                    })
                })
            }
            // The `throw` in the loop: `while (true) { try { release } catch (.. e) { t =
            // e; continue; } throw t; }`.
            // (The catch's setting is told by the reads of `t` below.)
            [w, tr, ex, ca, _, cont, close, _, close2] => {
                let again = match w.strip_suffix(": while (true) {") {
                    Some(c) => format!("continue {c};"),
                    None => "continue;".to_string(),
                };
                w.ends_with("while (true) {")
                    && ca.starts_with("} catch (java.lang.Throwable ")
                    && *tr == "try {"
                    && *ex == exit
                    && *cont == again
                    && *close == "}"
                    && *close2 == "}"
            }
            _ => false,
        };
        if !(plain || retried) {
            continue;
        }
        // The catches leaving the block: each wraps statements in a `try` of its own.
        let brk = format!("break {label};");
        let inner: String = (i + 1..j).map(line).collect();
        let breaks: Vec<usize> = (i + 1..j).filter(|&k| line(k).trim() == brk).collect();
        if inner.matches(&brk).count() != breaks.len() || breaks.is_empty() {
            continue;
        }
        if !spend(lines.len() / 32 + 1) {
            return None;
        }
        let mut dropped = vec![false; lines.len()];
        let mut shift = vec![0usize; lines.len()];
        let mut wraps: Vec<(usize, usize, usize)> = Vec::new();
        let mut ok = true;
        for &k in &breaks {
            let wrapped = (|| {
                let c = ind(line(k)).checked_sub(4)?;
                let (set, catch) = (line(k.checked_sub(1)?), line(k.checked_sub(2)?));
                let e = catch
                    .trim()
                    .strip_prefix("} catch (java.lang.Throwable ")
                    .and_then(|r| r.strip_suffix(") {"))?;
                let close = line(k + 1);
                if ind(catch) != c
                    || set.trim() != format!("{rt} = {e};")
                    || ind(close) != c
                    || close.trim() != "}"
                {
                    return None;
                }
                let h = (m + 1..k.saturating_sub(2))
                    .rev()
                    .steps()
                    .find(|&h| !quiet(line(h)) && ind(line(h)) == c)?;
                // Its `try`'s one catch, or the last after others (which stay).
                let head = line(h).trim();
                let alone = head == "try {";
                let after = head.starts_with("} catch (")
                    && !head.starts_with("} catch (java.lang.Throwable ");
                (alone || after).then_some((h, k, alone))
            })();
            let Some((h, k, alone)) = wrapped else {
                ok = false;
                break;
            };
            // Its `try` and where its statements end (the first catch).
            let opener = (|| {
                let c = ind(line(k)).checked_sub(4)?;
                let mut at_h = h;
                for _ in steps(0..256) {
                    let t = line(at_h).trim();
                    if t == "try {" {
                        let stop = (at_h + 1..k)
                            .steps()
                            .find(|&q| !quiet(line(q)) && ind(line(q)) == c)?;
                        return Some((at_h, stop));
                    }
                    if !t.starts_with("} catch (") {
                        return None;
                    }
                    at_h = (m + 1..at_h)
                        .rev()
                        .steps()
                        .find(|&q| !quiet(line(q)) && ind(line(q)) == c)?;
                }
                None
            })();
            let Some((try_at, body_end)) = opener else {
                ok = false;
                break;
            };
            let gone = if alone {
                vec![h, k.saturating_sub(2), k.saturating_sub(1), k, k + 1]
            } else {
                vec![k.saturating_sub(2), k.saturating_sub(1), k]
            };
            for d in gone {
                if let Some(slot) = dropped.get_mut(d) {
                    *slot = true;
                }
            }
            if alone {
                for s in shift
                    .get_mut(h + 1..k.saturating_sub(2))
                    .into_iter()
                    .flatten()
                {
                    *s += 4;
                }
            }
            wraps.push((try_at, body_end, k));
        }
        if !ok || reads_of(text, rt).len() != breaks.len() + 1 + usize::from(retried) {
            continue;
        }
        // It cannot complete normally, the catches leaving it gone (the statements they
        // wrap right in the body: a `throw` last among them leaves the block).
        let bare: Vec<String> = (i + 1..j)
            .filter(|&k| !dropped.get(k).copied().unwrap_or(false))
            .map(|k| {
                let l = line(k);
                let n = shift.get(k).copied().unwrap_or(0).min(ind(l));
                l.get(n..).unwrap_or(l).to_string()
            })
            .collect();
        let bare: Vec<&str> = bare.iter().map(String::as_str).collect();
        if !ends_abruptly(&bare, 0, bare.len(), b + 4, &[label]) {
            continue;
        }
        let at = |k: usize| ind(line(k)).saturating_sub(shift.get(k).copied().unwrap_or(0));
        // The last release right in the body ends the block (or, with none, the block
        // ends with it); nothing after it is in a catch (it would release twice) and
        // nothing after it releases.
        let exits: Vec<usize> = (m + 1..j).filter(|&k| line(k).trim() == exit).collect();
        let f = exits
            .iter()
            .rev()
            .find(|&&k| at(k) == b + 4)
            .copied()
            .unwrap_or(j);
        if others.iter().any(|&k| k < f) {
            continue;
        }
        // Each way out of the block before that releases right before it (a `throw` in
        // a catch's statements releases in the catch): the block does it then.
        let labels: Vec<&str> = (m + 1..j)
            .filter_map(|k| {
                let t = line(k).trim();
                // `X: {` or `X: while (...) {`.
                t.split_once(": ")
                    .filter(|(x, rest)| {
                        rest.ends_with('{')
                            && !x.is_empty()
                            && x.chars().all(|c| c.is_alphanumeric() || c == '_')
                    })
                    .map(|(x, _)| x)
            })
            .collect();
        let in_catch = |q: usize| wraps.iter().any(|&(h, e, _)| h < q && q < e);
        let gone = |p: usize| dropped.get(p).copied().unwrap_or(false);
        // A statement of one line that does not jump, release or open a block, outside the
        // statements a catch leaving the block wraps: one a release may be followed by
        // before leaving. The block then holds the lock through it, as other decompilers
        // write it: the same statements run in the same order, but a method it calls that
        // reads whether the lock is held, or waits for a thread wanting it, may act
        // otherwise; one calling such a method itself is not taken.
        let plain_stmt = |p: usize| {
            let t = line(p).trim();
            !gone(p)
                && !wraps.iter().any(|&(h, _, k)| h < p && p < k)
                && t.ends_with(';')
                && !t.contains("monitor_")
                && !["notify", "notifyAll", "wait", "holdsLock"]
                    .iter()
                    .any(|w| names_word(t, w))
                && ![
                    "return", "throw", "break", "continue", "if", "for", "while", "do", "switch",
                    "case", "default", "else", "try", "synchronized",
                ]
                .iter()
                .any(|w| {
                    t.strip_prefix(w)
                        .is_some_and(|r| r.starts_with([' ', ';', '(', ':', '{']))
                })
                // Not a labeled statement.
                && !t
                    .split_once(": ")
                    .is_some_and(|(l, _)| word_name(l))
        };
        // (A line of those right after one at another depth: none, a `}` coming between.)
        let released_before = |q: usize| {
            (m + 1..q)
                .rev()
                .steps()
                .find(|&p| {
                    !quiet(line(p)) && !(gone(p) && line(p).trim() != exit) && !plain_stmt(p)
                })
                .is_some_and(|p| line(p).trim() == exit)
        };
        // The headers of the blocks holding line `q` in the body.
        let holders = |q: usize| {
            let d = ind(line(q));
            (b + 4..d)
                .step_by(4)
                .filter_map(|lv| {
                    (m + 1..q)
                        .rev()
                        .steps()
                        .find(|&p| !quiet(line(p)) && ind(line(p)) == lv)
                        .map(|p| line(p).trim())
                })
                .collect::<Vec<_>>()
        };
        let in_loop = |q: usize, switch_too: bool| {
            holders(q).iter().any(|h| {
                // Its label left out.
                let h = h
                    .split_once(": ")
                    .filter(|(l, _)| !l.contains(' ') && !l.contains('('))
                    .map_or(*h, |(_, r)| r);
                h.contains("while (")
                    || h.starts_with("for (")
                    || h == "do {"
                    || (switch_too && h.starts_with("switch ("))
            })
        };
        let unreleased = (m + 1..f).steps().any(|q| {
            if dropped.get(q).copied().unwrap_or(false) {
                return false;
            }
            let t = line(q).trim();
            // The jump of the statement, alone or after a one-line `if (...)` or a `case`.
            let jump = if t.starts_with("if (") {
                t.rsplit_once(") ").map_or(t, |(_, j)| j)
            } else if t.starts_with("case ") || t.starts_with("default:") {
                t.split_once(": ").map_or(t, |(_, j)| j)
            } else {
                t
            };
            let conditional = jump.len() != t.len();
            let target = jump.split(' ').nth(1).and_then(|l| l.strip_suffix(';'));
            let out = jump == "return;"
                || jump.starts_with("return ")
                || (jump.starts_with("throw ") && !in_catch(q))
                || ((jump.starts_with("break ") || jump.starts_with("continue "))
                    && target.is_some_and(|l| !labels.contains(&l)))
                || (jump == "break;" && !in_loop(q, true))
                || (jump == "continue;" && !in_loop(q, false));
            out && (conditional || !released_before(q))
        });
        if unreleased {
            continue;
        }
        // (After the last release in a catch's statements: only a jump throwing nothing.)
        let still = |q: usize| {
            let t = line(q).trim();
            quiet(line(q))
                || ["return", "break", "continue"].iter().any(|w| {
                    t.strip_prefix(w)
                        .and_then(|r| r.strip_suffix(';'))
                        .is_some_and(|r| r.is_empty() || r.strip_prefix(' ').is_some_and(pure))
                })
        };
        if exits.iter().any(|&k| k > f)
            || wraps.iter().any(|&(h, _, k)| {
                h > f || (h < f && !(f + 1..k.saturating_sub(2)).steps().all(still))
            })
        {
            continue;
        }
        // The other releases are followed by leaving.
        let early_ok = exits.iter().filter(|&&k| k != f).all(|&k| {
            let next = (k + 1..j).steps().find(|&q| {
                !quiet(line(q)) && !dropped.get(q).copied().unwrap_or(false) && !plain_stmt(q)
            });
            next.is_some_and(|q| {
                let s = line(q).trim();
                let returned = s.strip_prefix("return ").and_then(|r| r.strip_suffix(';'));
                let thrown = s.strip_prefix("throw ").and_then(|r| r.strip_suffix(';'));
                at(q) == at(k)
                    && (s == "return;"
                        || returned.is_some_and(pure)
                        || thrown.is_some_and(name)
                        || (returned.is_none()
                            && thrown.is_none()
                            && leaves(s, label)
                            && !s
                                .split(' ')
                                .nth(1)
                                .and_then(|l| l.strip_suffix(';'))
                                .is_some_and(|l| labels.contains(&l))))
            })
        });
        if !early_ok {
            continue;
        }
        for &k in &exits {
            if let Some(slot) = dropped.get_mut(k) {
                *slot = true;
            }
        }
        // Line `l` with `n` spaces less (a comment less deep put at `fallback`).
        let dedent = |l: &str, n: usize, fallback: usize| -> String {
            if l.trim().is_empty() {
                return l.to_string();
            }
            match l.strip_prefix(&" ".repeat(n)) {
                Some(r) => r.to_string(),
                None => format!("{}{}", " ".repeat(fallback), l.trim_start()),
            }
        };
        let pad = " ".repeat(b);
        let mut out = String::with_capacity(text.len());
        out.extend((0..i).map(line));
        for k in steps(i + 1..m) {
            out.push_str(&dedent(line(k), 4, b));
        }
        out.push_str(&format!("{pad}synchronized ({x}) {{\n"));
        for k in steps(m + 1..f) {
            if !dropped.get(k).copied().unwrap_or(false) {
                out.push_str(&dedent(line(k), shift.get(k).copied().unwrap_or(0), b + 4));
            }
        }
        out.push_str(&format!("{pad}}}\n"));
        for k in steps(f + 1..j) {
            if !dropped.get(k).copied().unwrap_or(false) {
                out.push_str(&dedent(line(k), shift.get(k).copied().unwrap_or(0) + 4, b));
            }
        }
        out.extend((end..lines.len()).map(line));
        return Some((out, rt.to_string()));
    }
    None
}

/// Whether the statements of `lines` from `from` to `to` (exclusive), right in a block at
/// indentation `d`, cannot complete normally: the last returns, throws, breaks or
/// continues out (a `break` of a label in `inner`, one of the blocks in between, does
/// not), or is an `if` whose branches all end so with an `else`, a `while (true)` no
/// `break` leaves, a labeled or `synchronized` block ending so, or a `try` (no
/// `finally`) whose statements and catches all end so (JLS 14.22).
fn ends_abruptly(lines: &[&str], from: usize, to: usize, d: usize, inner: &[&str]) -> bool {
    ends_abruptly_at(lines, from, to, d, inner, 0)
}

fn ends_abruptly_at(
    lines: &[&str],
    from: usize,
    to: usize,
    d: usize,
    inner: &[&str],
    depth: usize,
) -> bool {
    let line = |k: usize| lines.get(k).copied().unwrap_or("");
    let ind = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let quiet = |l: &str| {
        let t = l.trim();
        t.is_empty()
            || t.starts_with("//")
            || (t.starts_with("/*")
                && t.ends_with("*/")
                && t.find("*/").is_some_and(|e| e + 2 == t.len()))
    };
    if depth > 64 {
        return false;
    }
    let Some(q) = (from..to).rev().steps().find(|&k| !quiet(line(k))) else {
        return false;
    };
    if ind(line(q)) != d {
        return false;
    }
    let t = line(q).trim();
    if t != "}" {
        let target = t.split(' ').nth(1).and_then(|l| l.strip_suffix(';'));
        return t == "return;"
            || t.starts_with("return ")
            || t.starts_with("throw ")
            || ((t.starts_with("break ") || t.starts_with("continue "))
                && target.is_some_and(|l| !inner.contains(&l)));
    }
    // The header of the block `}` closes: the last line before it as deep.
    let header = |close: usize| {
        (from..close)
            .rev()
            .steps()
            .find(|&k| !quiet(line(k)) && ind(line(k)) == d)
    };
    let body = |h: usize, close: usize, inner: &[&str]| {
        ends_abruptly_at(lines, h + 1, close, d + 4, inner, depth + 1)
    };
    let Some(h) = header(q) else {
        return false;
    };
    let head = line(h).trim();
    if head == "} else {" {
        // Each branch of the chain ends so.
        if !body(h, q, inner) {
            return false;
        }
        let mut close = h;
        for _ in steps(0..256) {
            let Some(h2) = header(close) else {
                return false;
            };
            let head2 = line(h2).trim();
            if !body(h2, close, inner) {
                return false;
            }
            if head2.starts_with("if (") {
                return true;
            }
            if !head2.starts_with("} else if (") {
                return false;
            }
            close = h2;
        }
        return false;
    }
    if head.ends_with("while (true) {") {
        // No `break` leaves it (an unlabeled one might be of a loop or switch inside:
        // taken as leaving).
        let label = head.strip_suffix(": while (true) {");
        return !(h + 1..q).map(line).any(|l| {
            let s = l.trim();
            s == "break;"
                || s.ends_with(" break;")
                || label.is_some_and(|c| s.ends_with(&format!("break {c};")))
        });
    }
    if is_label_open(head) {
        let Some(label) = head.strip_suffix(": {") else {
            return false;
        };
        let brk = format!("break {label};");
        let mut more = inner.to_vec();
        more.push(label);
        return body(h, q, &more) && !(h + 1..q).map(line).any(|l| l.contains(&brk));
    }
    if head.starts_with("synchronized (") && head.ends_with(") {") {
        return body(h, q, inner);
    }
    if head.starts_with("} catch (") {
        // A `try` (no `finally`) whose statements and catches all end so.
        if !body(h, q, inner) {
            return false;
        }
        let mut close = h;
        for _ in steps(0..256) {
            let Some(h2) = header(close) else {
                return false;
            };
            let head2 = line(h2).trim();
            if !body(h2, close, inner) {
                return false;
            }
            if head2 == "try {" {
                return true;
            }
            if !head2.starts_with("} catch (") {
                return false;
            }
            close = h2;
        }
    }
    false
}

/// Constructor body `body` whose one `super();` right in it or in labeled blocks only
/// (`L0010: {`, left only by breaks: the call, which every way to the end runs, runs
/// once) (a call of `Object`'s constructor, which does nothing) comes after other
/// statements, with it first, for a class whose objects have no `finalize()` (some
/// machines register an object for it when that call returns, and the statements
/// before it may throw): nothing can see the difference, and a compiler wants it first.
/// None otherwise.
fn object_super_first(body: &str) -> Option<String> {
    const CALL: &str = "        super();\n";
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    let calls: Vec<usize> = (0..lines.len())
        .filter(|&k| lines.get(k).is_some_and(|l| l.trim() == "super();"))
        .collect();
    let [at] = calls.as_slice() else {
        return None;
    };
    let quiet = |l: &str| {
        let t = l.trim();
        t.is_empty() || t.starts_with("//") || t.starts_with("/*")
    };
    if !in_labeled_blocks(&lines, *at)
        || (0..*at)
            .steps()
            .all(|k| lines.get(k).is_none_or(|l| quiet(l)))
        || lines.iter().steps().any(|l| l.trim().starts_with("this("))
    {
        return None;
    }
    let mut out = String::with_capacity(body.len());
    out.push_str(CALL);
    for (k, l) in steps(lines.iter().enumerate()) {
        if k != *at {
            out.push_str(l);
        }
    }
    Some(out)
}

/// Whether line `at` of a body's `lines` is a statement right in it (eight spaces in) or
/// in labeled blocks only (`L0010: {`, each four spaces deeper), nothing between their
/// opening and the line closing one.
fn in_labeled_blocks(lines: &[&str], at: usize) -> bool {
    let indent = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let Some(mut depth) = lines.get(at).map(|l| indent(l)) else {
        return false;
    };
    if depth < 8 || depth % 4 != 0 {
        return false;
    }
    let mut k = at;
    while depth > 8 {
        // The block opening at the depth above: the nearest line before less deep.
        let Some(open) = (0..k).rev().steps().find(|&j| {
            lines
                .get(j)
                .is_some_and(|l| !l.trim().is_empty() && indent(l) < depth)
        }) else {
            return false;
        };
        let Some(l) = lines.get(open) else {
            return false;
        };
        let label = l.trim().strip_suffix(": {").is_some_and(|n| {
            n.strip_prefix('L')
                .is_some_and(|h| !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()))
        });
        if !label || indent(l) != depth - 4 {
            return false;
        }
        depth -= 4;
        k = open;
    }
    true
}

/// Whether `e` is a plain local name or a number, `true`, `false` or `null`: read by
/// a `super(...)` moved before field writes, it stays the same.
fn plain_value(e: &str) -> bool {
    let digits = e.strip_prefix('-').unwrap_or(e);
    let number = digits.starts_with(|c: char| c.is_ascii_digit())
        && digits
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.');
    let name = e.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && e.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    number || (name && e != "this" && e != "super")
}

/// Constructor body `body` whose one `super(...)` call, right in it and of plain values
/// only, comes after statements that only set fields of `this` to plain values, with it
/// first. The caller knows the called constructor never lets `this` be seen, so nothing
/// can read those fields before they are set (a superclass's constructor cannot name
/// them). With `pure` (each constructor up to `Object`'s also reads and changes nothing
/// but `this` and throws nothing), also after other statements of the body itself, one
/// a line, that neither name `this` nor leave the body nor set what the call passes:
/// neither side can see what the other does. Not a `this(...)` call: a constructor of
/// the same class may read or set them. None otherwise.
fn quiet_super_first(body: &str, pure: bool) -> Option<String> {
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    let calls: Vec<usize> = (0..lines.len())
        .filter(|&k| {
            lines.get(k).is_some_and(|l| {
                let t = l.trim_start();
                t.starts_with("super(") || t.starts_with("this(")
            })
        })
        .collect();
    let [at] = calls.as_slice() else {
        return None;
    };
    let call = lines.get(*at)?;
    let inner = call
        .strip_prefix("        ")
        .filter(|t| !t.starts_with(' '))?
        .trim_end()
        .strip_prefix("super(")?
        .strip_suffix(");")?;
    if !inner.is_empty() && !inner.split(", ").all(plain_value) {
        return None;
    }
    let quiet = |t: &str| t.is_empty() || t.starts_with("//") || t.starts_with("/*");
    let mut sets = 0usize;
    for k in steps(0..*at) {
        let l = lines.get(k)?;
        let t = l.trim();
        if quiet(t) {
            continue;
        }
        // A statement of the body itself (not in a block), whole on its line.
        if !l.starts_with("        ") || l.starts_with("         ") || !t.ends_with(';') {
            return None;
        }
        if let Some((field, value)) = t
            .strip_prefix("this.")
            .and_then(|r| r.strip_suffix(';'))
            .and_then(|r| r.split_once(" = "))
        {
            let field_ok = !field.is_empty()
                && field
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
            if !field_ok || !plain_value(value) {
                return None;
            }
            sets += 1;
            continue;
        }
        // Any other statement neither naming `this` (nor `super`) nor leaving the body,
        // and not assigning a variable the call passes: what it does the constructor
        // called cannot see, nor it what that constructor does (each constructor up to
        // `Object`'s is pure: it reads and changes nothing but `this`, throws nothing).
        if !pure {
            return None;
        }
        let jumps = ["return", "throw", "break", "continue", "goto"]
            .iter()
            .any(|j| names_word(t, j));
        let names_this = names_word(t, "this") || names_word(t, "super");
        let sets_arg = t.split_once(" = ").is_some_and(|(lhs, _)| {
            !inner.is_empty() && inner.split(", ").any(|a| a == lhs.trim())
        });
        // A line closing a block (`} while (x);`) is no statement of its own.
        if jumps || names_this || sets_arg || t.starts_with('}') {
            return None;
        }
        sets += 1;
    }
    if sets == 0 {
        return None;
    }
    let mut out = String::with_capacity(body.len());
    out.push_str(call);
    for (k, l) in steps(lines.iter().enumerate()) {
        if k != *at {
            out.push_str(l);
        }
    }
    Some(out)
}

/// The parameters of the method whose header ends text `out` (`... name(T a, U b)
/// throws X {`): their names, their types as written, and the `throws` clause (with its
/// leading space, or empty). None when it cannot be read.
pub fn declared_params(out: &str) -> Option<(Vec<String>, Vec<String>, String)> {
    params_of(out, false)
}

/// As [`declared_params`], a register named after a name (`x /* v1 */`) dropped: for a
/// pass reading only the names and types (one writing the header again reads it whole).
pub fn named_params(out: &str) -> Option<(Vec<String>, Vec<String>, String)> {
    params_of(out, true)
}

fn params_of(out: &str, named: bool) -> Option<(Vec<String>, Vec<String>, String)> {
    // The last line opening a block, past comments written after it.
    let header = out
        .trim_end()
        .rsplit('\n')
        .take(4)
        .map(str::trim)
        .find(|l| l.ends_with('{'))
        .filter(|l| l.contains('('))?;
    let body = header.strip_suffix('{')?.trim_end();
    let close = body.rfind(')')?;
    let throws = body.get(close + 1..)?.to_string();
    if !(throws.is_empty() || throws.starts_with(" throws ")) {
        return None;
    }
    // The opening parenthesis matching it.
    let mut depth = 0i32;
    let mut open = None;
    for (i, c) in steps(body.get(..=close)?.char_indices().rev()) {
        match c {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    open = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let list = body.get(open? + 1..close)?;
    let (mut names, mut types) = (Vec::new(), Vec::new());
    if list.trim().is_empty() {
        return Some((names, types, throws));
    }
    let mut depth = 0i32;
    let mut from = 0;
    let mut parts = Vec::new();
    for (i, c) in list.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(list.get(from..i)?);
                from = i + 1;
            }
            _ => {}
        }
    }
    parts.push(list.get(from..)?);
    for part in parts {
        let part = part.trim();
        // A register named after the name (`x /* v1 */`): dropped when asked.
        let part = match part.rfind(" /* ") {
            Some(k) if named && part.ends_with(" */") => part.get(..k)?,
            _ => part,
        };
        let (t, n) = part.rsplit_once(' ')?;
        // Annotations and modifiers before the type: not read.
        if t.contains('@') || t.starts_with("final ") || t.contains("/*") {
            return None;
        }
        names.push(n.to_string());
        types.push(t.to_string());
    }
    Some((names, types, throws))
}

/// Whether trimmed line `t` opens a labeled block `L<hex>: {`.
fn is_label_open(t: &str) -> bool {
    t.strip_prefix('L')
        .and_then(|r| r.strip_suffix(": {"))
        .is_some_and(|h| !h.is_empty() && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// A body's text without a last statement `return;` right in it (comments after it
/// stay): the end returns anyway, and an initializer may not have one.
fn without_last_return(mut text: String) -> String {
    const RET: &str = "        return;\n";
    let mut at = 0;
    let spans: Vec<(usize, usize)> = text
        .split_inclusive('\n')
        .map(|l| {
            at += l.len();
            (at - l.len(), at)
        })
        .collect();
    let last = spans.iter().rev().find(|&&(s, e)| {
        let line = text.get(s..e).unwrap_or_default();
        !(line.trim_start().starts_with("//") || line.trim().is_empty())
    });
    if let Some(&(s, e)) = last
        && text.get(s..e) == Some(RET)
    {
        text.replace_range(s..e, "");
    }
    text
}

/// A loop's text `code` (`{ind}[{l}: ]while (true) {`, its body, `{ind}}`) with:
/// with `exit` (`break L;` out of a block holding just the loop, and the tests written
/// `if (test) break L;`), each such `break` made `break {l};`, and a first statement
/// `if (test) break {l};` made the loop's own test (`while (!test)`, comments before it
/// going before the loop); a last `continue {l};` gone (the end goes back anyway); the
/// label only while a `break` or `continue` names it. `None` if `code` is not such text.
fn rewhile(
    code: &str,
    l: &str,
    ind: &str,
    exit: Option<(&str, Option<&HashMap<String, String>>)>,
) -> Option<String> {
    let lines: Vec<&str> = code.split_inclusive('\n').collect();
    let (opener, rest) = lines.split_first()?;
    let (closer, body) = rest.split_last()?;
    let head = opener.strip_prefix(ind)?;
    let head = head.strip_prefix(&format!("{l}: ")).unwrap_or(head);
    if head != "while (true) {\n" || *closer != format!("{ind}}}\n") {
        return None;
    }
    let bind = format!("{ind}    ");
    let own = format!("break {l};");
    let mut body: Vec<String> = body
        .iter()
        .map(|line| {
            // A `break` ends its line (text in a literal never does: a quote follows).
            match exit.and_then(|(brk, _)| line.strip_suffix(&format!("{brk}\n"))) {
                Some(code) => format!("{code}{own}\n"),
                None => line.to_string(),
            }
        })
        .collect();
    let mut before = String::new();
    let mut test = "true".to_string();
    if let Some((_, Some(guards))) = exit {
        // The first statement, past comments.
        let first = body
            .iter()
            .position(|x| !x.trim_start().starts_with("//") && !x.trim().is_empty());
        let opposite = first.and_then(|i| {
            let t = body
                .get(i)?
                .strip_prefix(&bind)?
                .strip_suffix(&format!(" {own}\n"))?;
            let o = guards.get(t)?;
            Some((i, o.strip_prefix("if (")?.strip_suffix(')')?.to_string()))
        });
        if let Some((i, o)) = opposite {
            for c in steps(body.drain(..i)) {
                before.push_str(c.strip_prefix("    ").unwrap_or(&c));
            }
            body.remove(0);
            test = o;
        }
    }
    if body
        .last()
        .is_some_and(|x| *x == format!("{bind}continue {l};\n"))
    {
        body.pop();
    }
    // A `break` or `continue` ends its line (a literal never does).
    let again = format!("continue {l};\n");
    let named = body
        .iter()
        .any(|x| x.ends_with(&format!("{own}\n")) || x.ends_with(&again));
    let mut out = before;
    out.push_str(ind);
    if named {
        out.push_str(l);
        out.push_str(": ");
    }
    out.push_str(&format!("while ({test}) {{\n"));
    for x in &body {
        out.push_str(x);
    }
    out.push_str(closer);
    Some(out)
}

/// `code` (a labeled block's, lines indented `ind`) with each line `{test} {brk}` right
/// in it (a test in `guards`, by its opposite) made `{opposite} {` around the lines
/// after it, or dropped with none (a test has no effect of its own); `None` unless
/// every `brk` is such a line (and one is). With it, where each line kept starts in
/// `code` and in the text written (see [`moved_loops`]).
fn unguard(
    code: &str,
    guards: &HashMap<String, String>,
    brk: &str,
    ind: &str,
) -> Option<(String, Vec<(usize, usize)>)> {
    let tail = format!(" {brk}");
    let mut out = String::with_capacity(code.len() + code.len() / 4);
    let mut level = 0usize;
    let mut tests = 0usize;
    // Where the innermost `if` opened, while nothing follows it.
    let mut bare: Vec<usize> = Vec::new();
    let mut moves = Vec::new();
    let mut from = 0;
    for line in code.split_inclusive('\n') {
        let at = from;
        from += line.len();
        let core = line.strip_suffix('\n').unwrap_or(line);
        let opposite = core
            .strip_prefix(ind)
            .and_then(|r| r.strip_suffix(&tail))
            .and_then(|t| guards.get(t));
        match opposite {
            Some(o) => {
                bare.push(out.len());
                out.push_str(ind);
                out.push_str(&"    ".repeat(level));
                out.push_str(o);
                out.push_str(" {\n");
                level += 1;
                tests += 1;
            }
            None if core.is_empty() => out.push_str(line),
            None => {
                bare.clear();
                moves.push((at, out.len()));
                out.push_str(&"    ".repeat(level));
                out.push_str(line);
            }
        }
    }
    if tests == 0 || code.matches(brk).count() != tests {
        return None;
    }
    // Tests with nothing after them (blank lines at most) go.
    if let Some(&at) = bare.first() {
        out.truncate(at);
        level -= bare.len();
        // (No line kept after them, so none goes: kept as what the moves mean.)
        moves.retain(|&(_, new)| new < at);
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    for k in steps((0..level).rev()) {
        out.push_str(ind);
        out.push_str(&"    ".repeat(k));
        out.push_str("}\n");
    }
    Some((out, moves))
}

/// `text` without the ranges `drop` (in order, not overlapping) that lie before `end`,
/// up to `end`.
fn cut(text: &str, drop: &[(usize, usize)], end: usize) -> Option<String> {
    let mut out = String::with_capacity(end);
    let mut at = 0;
    for &(s, e) in drop {
        if s >= end {
            break;
        }
        out.push_str(text.get(at..s)?);
        at = e.min(end);
    }
    out.push_str(text.get(at..end)?);
    Some(out)
}

/// A branch, for writing as `break` or `continue`: the statement's parts (the line's
/// text before the statement stays).
#[derive(Clone)]
struct Jump {
    kind: JumpKind,
}

#[derive(Clone)]
enum JumpKind {
    Goto,
    /// `if (..)` jumping to the offset, and the `if` of the opposite test.
    If(String, String, u32),
    /// `switch (..)`, and each case's key and target offset.
    Switch(String, Vec<(i64, u32)>),
}

/// Counting nodes' blocks stops past this many.
const SIZE_CAP: usize = 256;

/// Blocks in `nodes` (those inline in them and those nested too), counted up to a little
/// past `cap`.
fn size_of(nodes: &[Node], cap: usize) -> usize {
    let mut n = 0;
    let mut work: Vec<&[Node]> = vec![nodes];
    while let Some(ns) = work.pop() {
        for x in ns {
            if n > cap {
                return n;
            }
            match x {
                Node::Block { block: _, exits } => {
                    n += 1;
                    for (_, e) in exits {
                        if let Exit::Inline(i) = e {
                            work.push(i);
                        }
                    }
                }
                Node::Labeled(_, i) | Node::Loop(_, i) => work.push(i),
            }
        }
    }
    n
}

fn loop_label(off: u32) -> String {
    format!("C{off:04x}")
}

/// `out` cut back to its first `at` bytes, the loops (`loops`: by head, where each
/// starts in `out`) written from there on forgotten (their text gone or moved).
fn cut_at(out: &mut String, loops: &mut HashMap<u32, usize>, at: usize) {
    out.truncate(at);
    loops.retain(|_, start| *start < at);
}

/// `out` from `at` on written `text` instead (see [`cut_at`]); loop `h`, when given,
/// recorded at `at` again (where its text, or comments put before it, starts: what is
/// there is read again before it is taken as the loop's).
fn rewrite_at(
    out: &mut String,
    loops: &mut HashMap<u32, usize>,
    at: usize,
    text: &str,
    h: Option<u32>,
) {
    cut_at(out, loops, at);
    out.push_str(text);
    if let Some(h) = h {
        loops.insert(h, at);
    }
}

/// Where loops (`loops`: by head, where each starts) written from `body` on in `code`
/// (the text there) start once each line of it is written 4 spaces less, from `start`
/// instead: each place moved back by the spaces taken off the lines before it. Places
/// not at a line's start, or before `body`, are left out.
fn flattened_loops(
    loops: &HashMap<u32, usize>,
    code: &str,
    body: usize,
    start: usize,
) -> Vec<(u32, usize)> {
    // Each line's start in `code`, and where it is written now.
    let mut lines = Vec::new();
    let (mut at, mut off) = (0, 0);
    for line in code.split_inclusive('\n') {
        lines.push((at, at - off));
        at += line.len();
        if line.starts_with("    ") {
            off += 4;
        }
    }
    moved_loops(loops, body, &lines, start)
}

/// Where loops (`loops`: by head, where each starts) written from `body` on start once
/// the text from there is written again from `to`, its lines moved as `lines` says (each
/// a line's start in the text before, and in the text written; ascending). Places at no
/// such line's start, or before `body`, are left out (their text gone).
fn moved_loops(
    loops: &HashMap<u32, usize>,
    body: usize,
    lines: &[(usize, usize)],
    to: usize,
) -> Vec<(u32, usize)> {
    loops
        .iter()
        .filter_map(|(&h, &place)| {
            let rel = place.checked_sub(body)?;
            let k = lines.binary_search_by_key(&rel, |&(old, _)| old).ok()?;
            let &(_, new) = lines.get(k)?;
            Some((h, to + new))
        })
        .collect()
}

/// Of `loops` (each a head, its label, where its text was written in `out`), the one
/// starting last after `from` whose text is still there, at indent `ind`, running to
/// the end of `out`: a line's start `{ind}[{label}: ]while (true) {`, each line after
/// it but the last indented further, the last `{ind}}`. (A place written before may be
/// stale, the text since changed: what is there now is what is read.) Its head and where
/// it starts.
fn last_loop_in(
    out: &str,
    loops: &[(u32, String, usize)],
    from: usize,
    ind: &str,
) -> Option<(u32, usize)> {
    let whole = |label: &str, at: usize| {
        let line_start = at == 0 || out.get(..at).is_some_and(|t| t.ends_with('\n'));
        let Some(text) = out.get(at..).filter(|_| line_start) else {
            return false;
        };
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let head = lines.first().and_then(|l| l.strip_prefix(ind));
        let head = head.map(|h| h.strip_prefix(&format!("{label}: ")).unwrap_or(h));
        let Some(inside) = lines.len().checked_sub(1).and_then(|n| lines.get(1..n)) else {
            return false;
        };
        let deeper = format!("{ind} ");
        head == Some("while (true) {\n")
            && inside
                .iter()
                .all(|l| l.trim().is_empty() || l.starts_with(&deeper))
            && lines.last().is_some_and(|l| *l == format!("{ind}}}\n"))
    };
    // The latest first: the first whose text is the loop's (most often the first looked at).
    let mut after: Vec<&(u32, String, usize)> =
        loops.iter().filter(|(_, _, at)| *at >= from).collect();
    after.sort_by_key(|(h, _, at)| std::cmp::Reverse((*at, *h)));
    after
        .into_iter()
        .find(|(_, label, at)| whole(label, *at))
        .map(|(h, _, at)| (*h, *at))
}

/// Writes a body planned as labeled blocks and loops: each block's lines in plan order,
/// its branches as `break` and `continue`, indented by nesting. `None` where the plan
/// and the lines disagree (the caller then writes the lines as they are).
struct Render<'a> {
    cfg: &'a Cfg,
    /// Block starting at an offset.
    block_at: HashMap<u32, u32>,
    lines: HashMap<u32, &'a Line>,
    jumps: &'a HashMap<u32, Jump>,
    /// The handlers of the throwing instruction at an offset, in order: the type caught
    /// and the handler's offset.
    catches: &'a dyn Fn(u32) -> Option<Vec<(String, u32)>>,
    /// Per handler offset, the variable its caught exception goes to.
    caught: &'a HashMap<u32, String>,
    /// Offsets of `new`s folded into their constructor call.
    folded: &'a HashSet<u32>,
    /// Exception edges (block, handler) no `catch` takes.
    uncaught: &'a HashSet<(u32, u32)>,
    /// The name of a `catch`'s exception.
    exn: &'a str,
    out: String,
    limit: usize,
    /// Labeled blocks (false) and loops (true) open here, by the block they name: a
    /// `break` or `continue` names one of them or the body is not written so.
    open: Vec<(bool, u32)>,
    /// The last `try`: where its catches start and end in `out`, its depth and their
    /// text; and whether only lines of code were written since (no scope, branch or
    /// exit), so the next `try` with the same catches can take them in.
    last_try: Option<(usize, usize, usize, String)>,
    plain: bool,
    /// Per labeled block, the tests written `if (test) break L;` to it, each with its
    /// opposite: when every `break` to it is one of them right in it, each becomes
    /// `if (opposite) {` around the rest instead, and the block goes.
    guards: HashMap<u32, HashMap<String, String>>,
    /// Per loop written, by its head, where its text starts in `out`.
    loops: HashMap<u32, usize>,
}

impl Render<'_> {
    /// `out` cut back to its first `at` bytes (see [`cut_at`]).
    fn cut(&mut self, at: usize) {
        cut_at(&mut self.out, &mut self.loops, at);
    }

    /// `out` from `at` on written `text` instead (see [`rewrite_at`]).
    fn rewrite(&mut self, at: usize, text: &str, h: Option<u32>) {
        rewrite_at(&mut self.out, &mut self.loops, at, text, h);
    }

    /// The loop written last in `out` after `from`, at indent `ind`, whose text runs to the
    /// end of `out` (see [`last_loop_in`]): its head and where it starts.
    fn last_loop(&self, from: usize, ind: &str) -> Option<(u32, usize)> {
        let loops: Vec<(u32, String, usize)> = self
            .loops
            .iter()
            .filter_map(|(&h, &at)| Some((h, loop_label(self.first(h)?), at)))
            .collect();
        last_loop_in(&self.out, &loops, from, ind)
    }

    fn first(&self, b: u32) -> Option<u32> {
        let blk = self.cfg.blocks.get(b as usize)?;
        Some(self.cfg.insns.get(blk.insns.start as usize)?.offset)
    }

    /// Text already indented by 8, indented by `depth` more levels.
    fn put(&mut self, depth: usize, text: &str) {
        for l in steps(text.lines()) {
            if l.is_empty() {
                self.out.push('\n');
                continue;
            }
            for _ in steps(0..depth) {
                self.out.push_str("    ");
            }
            self.out.push_str(l);
            self.out.push('\n');
        }
    }

    fn stmt(&mut self, depth: usize, s: &str) {
        self.plain = false;
        self.put(depth, &format!("        {s}"));
    }

    fn nodes(&mut self, nodes: &[Node], depth: usize) -> Option<()> {
        // (Nested no deeper than the plan is made.)
        if depth > NODES_DEPTH {
            return None;
        }
        for n in nodes {
            if self.out.len() > self.limit {
                return None;
            }
            match n {
                Node::Labeled(b, inner) => {
                    let l = label(self.first(*b)?);
                    let start = self.out.len();
                    self.stmt(depth, &format!("{l}: {{"));
                    let body = self.out.len();
                    self.open.push((false, *b));
                    self.nodes(inner, depth + 1)?;
                    self.open.pop();
                    // A `break` last in the block goes where its end goes anyway.
                    let brk = format!("break {l};");
                    // The whole line, from the end of the one before (the opener at least).
                    let last = format!("\n{}{brk}\n", " ".repeat(8 + 4 * (depth + 1)));
                    let mut falls =
                        self.out.len() + 1 >= body + last.len() && self.out.ends_with(&last);
                    if falls {
                        self.cut(self.out.len() - last.len() + 1);
                    }
                    let ind = " ".repeat(8 + 4 * (depth + 1));
                    // A block ending with a loop: leaving it from the loop is leaving the
                    // loop (nothing after it in the block).
                    // (Past code before it, not where a lock is taken or a handler leaves:
                    // what is written of those is read again by the `break` it names.)
                    let whole = |at: usize| {
                        at == body
                            || self.out.get(body..).is_some_and(|t| {
                                !t.contains("monitor_enter(") && !t.contains("} catch (")
                            })
                    };
                    if let Some((h, at)) = self.last_loop(body, &ind)
                        && whole(at)
                        && let Some(code) = self.out.get(at..)
                        && code.contains(&brk)
                    {
                        let c = loop_label(self.first(h)?);
                        let guards = self.guards.get(b);
                        if let Some(text) = rewhile(code, &c, &ind, Some((&brk, guards))) {
                            self.rewrite(at, &text, Some(h));
                            falls = true;
                        }
                    }
                    if let Some(code) = self.out.get(body..)
                        && let Some((nested, lines)) = self
                            .guards
                            .remove(b)
                            .and_then(|g| unguard(code, &g, &brk, &ind))
                    {
                        // Its loops where they are written now.
                        let moved = moved_loops(&self.loops, body, &lines, body);
                        self.cut(body);
                        self.out.push_str(&nested);
                        self.loops.extend(moved);
                        // The code after each test runs on to the end, as its `break`.
                        falls = true;
                    }
                    match self.out.get(body..) {
                        // No `break` left to it: the code without the block.
                        Some(code) if !code.contains(&brk) => {
                            let mut flat = String::with_capacity(code.len());
                            for line in code.split_inclusive('\n') {
                                flat.push_str(line.strip_prefix("    ").unwrap_or(line));
                            }
                            // Its loops where they are written now.
                            let moved = flattened_loops(&self.loops, code, body, start);
                            self.cut(start);
                            self.out.push_str(&flat);
                            self.loops.extend(moved);
                            self.plain = false;
                            // Nothing goes to the block's end (its code never runs off
                            // the end): the join's code after it, the rest here, is
                            // never reached (a handler no `catch` takes).
                            if !falls {
                                return Some(());
                            }
                        }
                        _ => self.stmt(depth, "}"),
                    }
                }
                Node::Loop(b, inner) => {
                    let l = loop_label(self.first(*b)?);
                    let start = self.out.len();
                    self.loops.insert(*b, start);
                    self.stmt(depth, &format!("{l}: while (true) {{"));
                    self.open.push((true, *b));
                    self.nodes(inner, depth + 1)?;
                    self.open.pop();
                    self.stmt(depth, "}");
                    let ind = " ".repeat(8 + 4 * depth);
                    if let Some(text) = rewhile(self.out.get(start..)?, &l, &ind, None) {
                        self.rewrite(start, &text, Some(*b));
                    }
                }
                Node::Block { block, exits } => self.block(*block, exits, depth)?,
            }
        }
        Some(())
    }

    fn exit_to(exits: &[(u32, Exit)], b: u32) -> Option<&Exit> {
        exits.iter().find(|(t, _)| *t == b).map(|(_, x)| x)
    }

    /// An exit: after `head` (an `if`, the inline code in braces), or on its own.
    fn exit(&mut self, x: &Exit, depth: usize, head: Option<&str>) -> Option<()> {
        let h = head.map_or(String::new(), |h| format!("{h} "));
        match x {
            Exit::Break(t) => {
                self.open.contains(&(false, *t)).then_some(())?;
                self.stmt(depth, &format!("{h}break {};", label(self.first(*t)?)))
            }
            Exit::Continue(t) => {
                self.open.contains(&(true, *t)).then_some(())?;
                self.stmt(
                    depth,
                    &format!("{h}continue {};", loop_label(self.first(*t)?)),
                )
            }
            Exit::Inline(inner) => match head {
                None => self.nodes(inner, depth)?,
                Some(_) => {
                    self.stmt(depth, &format!("{h}{{"));
                    self.nodes(inner, depth + 1)?;
                    self.stmt(depth, "}");
                }
            },
        }
        Some(())
    }

    /// The throwing statement `stmt` at `offset` in a `try`, each handler's `catch`
    /// setting the variable its caught exception goes to and leaving for it.
    fn catch(
        &mut self,
        offset: u32,
        stmt: &str,
        exits: &[(u32, Exit)],
        depth: usize,
    ) -> Option<()> {
        let handlers = (self.catches)(offset)?;
        // The catches, written aside.
        let plain = self.plain;
        let code = std::mem::take(&mut self.out);
        let mut written = Some(());
        for (ty, addr) in handlers {
            let x = self
                .block_at
                .get(&addr)
                .and_then(|h| Self::exit_to(exits, *h))
                .filter(|x| !matches!(x, Exit::Inline(_)));
            let Some(x) = x else {
                written = None;
                break;
            };
            let e = self.exn;
            self.stmt(depth, &format!("}} catch ({ty} {e}) {{"));
            if let Some(v) = self.caught.get(&addr) {
                let v = v.clone();
                self.stmt(depth + 1, &format!("{v} = {e};"));
            }
            if self.exit(x, depth + 1, None).is_none() {
                written = None;
                break;
            }
        }
        self.stmt(depth, "}");
        let catches = std::mem::replace(&mut self.out, code);
        written?;
        match self.last_try.take() {
            // The same catches just before, only code since: one `try` takes it all.
            // (`plain`: no loop written since either, so no loop's place moves here.)
            Some((start, end, d, text))
                if plain && d == depth && text == catches && end <= self.out.len() =>
            {
                let since = self.out.split_off(end);
                self.cut(start);
                // Already at `depth`: one level more.
                self.put(1, &since);
            }
            _ => self.stmt(depth, "try {"),
        }
        self.put(depth + 1, stmt);
        let start = self.out.len();
        self.out.push_str(&catches);
        self.last_try = Some((start, self.out.len(), depth, catches));
        self.plain = true;
        Some(())
    }

    fn block(&mut self, b: u32, exits: &[(u32, Exit)], depth: usize) -> Option<()> {
        let blk = self.cfg.blocks.get(b as usize)?;
        let insns = self
            .cfg
            .insns
            .get(blk.insns.start as usize..blk.insns.end as usize)?;
        let last = insns.last().map(|i| i.offset);
        let gone = self.uncaught;
        let thrown = |taken: bool| {
            blk.succs
                .iter()
                .filter(move |e| {
                    e.kind == EdgeKind::Exception && gone.contains(&(b, e.to)) != taken
                })
                .map(|e| e.to)
        };
        let to_handler = thrown(true).next().is_some();
        let uncaught: Vec<u32> = thrown(false).collect();
        for i in insns {
            // A throw to a handler is written by a `catch` around its statement, except
            // a `new` folded into its constructor call: a `catch` with the same handlers
            // takes that (folding stops at the range's ends).
            let throws = Some(i.offset) == last && to_handler;
            let unwritten = throws && !self.folded.contains(&i.offset);
            let jump = if Some(i.offset) == last {
                self.jumps.get(&i.offset)
            } else {
                None
            };
            let Some(line) = self.lines.get(&i.offset).copied() else {
                if jump.is_some() || unwritten {
                    return None;
                }
                continue;
            };
            let (s, e) = line.stmt;
            let head = cut(&line.text, &line.drop, s)?;
            self.put(depth, &head);
            if Some(i.offset) == last {
                for &h in &uncaught {
                    let at = self.first(h)?;
                    self.stmt(depth, &Note::Uncaught(&at).to_string());
                }
            }
            if jump.is_some() {
                if throws {
                    return None;
                }
                continue;
            }
            let stmt = line.text.get(s..e)?;
            if throws && !stmt.is_empty() {
                self.catch(i.offset, stmt, exits, depth)?;
            } else if unwritten {
                return None;
            } else if !line.drop.contains(&(s, e)) {
                // Code that may throw with no `catch` here stays out of any `try`.
                if crate::ir::sem::can_throw(i.opcode) {
                    self.plain = false;
                }
                self.put(depth, stmt);
            }
            // Copies after it (moves of variables and numeric constants, which never
            // throw: a merged `try` may take them in).
            self.put(depth, line.text.get(e..)?);
        }
        // The successor reached by not jumping: the first normal one (the graph adds it
        // before any target).
        let fall = blk
            .succs
            .iter()
            .find(|e| e.kind != EdgeKind::Exception)
            .map(|e| e.to);
        match last.and_then(|o| self.jumps.get(&o)) {
            Some(Jump {
                kind: JumpKind::Goto,
                ..
            }) => {
                let t = fall?;
                self.exit(Self::exit_to(exits, t)?, depth, None)?;
            }
            Some(Jump {
                kind: JumpKind::If(cond, opposite, target),
                ..
            }) => {
                let t = *self.block_at.get(target)?;
                let f = blk
                    .succs
                    .iter()
                    .find(|e| e.kind != EdgeKind::Exception && e.to != t)
                    .map_or(t, |e| e.to);
                let (taken, fall) = (Self::exit_to(exits, t)?, Self::exit_to(exits, f)?);
                // Both ways to one place: no test, just the way.
                if t == f {
                    return self.exit(fall, depth, None);
                }
                // The shorter way tested first (in braces if inline), the longer written
                // after it: a chain of tests stays flat instead of nesting a level each.
                let size = |x: &Exit| match x {
                    Exit::Inline(n) => size_of(n, SIZE_CAP),
                    _ => 0,
                };
                let (first, test, other, second) = if size(fall) < size(taken) {
                    (fall, opposite, cond, taken)
                } else {
                    (taken, cond, opposite, fall)
                };
                self.exit(first, depth, Some(test))?;
                if let Exit::Break(c) = first {
                    self.guards
                        .entry(*c)
                        .or_default()
                        .insert(test.clone(), other.clone());
                }
                self.exit(second, depth, None)?;
            }
            Some(Jump {
                kind: JumpKind::Switch(head, cases),
                ..
            }) => {
                self.stmt(depth, &format!("{head} {{"));
                // Exits by target: a switch may have many.
                let by: HashMap<u32, &Exit> = exits.iter().map(|(t, x)| (*t, x)).collect();
                for (key, target) in cases {
                    let t = *self.block_at.get(target)?;
                    self.exit(by.get(&t)?, depth + 1, Some(&format!("case {key}:")))?;
                }
                self.stmt(depth, "}");
                self.exit(Self::exit_to(exits, fall?)?, depth, None)?;
            }
            None => {
                if let Some(f) = fall {
                    self.exit(Self::exit_to(exits, f)?, depth, None)?;
                }
            }
        }
        Some(())
    }
}

#[cfg(test)]
const TIDY_WORK: u64 = 32 << 20;

thread_local! {
    /// Work the text passes may still do: no bound outside [`tidy_begin`]'s.
    static TIDY_LEFT: std::cell::Cell<u64> = const { std::cell::Cell::new(u64::MAX) };
}

/// Takes `n` from the work left; whether that much was left (none is, after one
/// that was not).
pub(super) fn spend(n: usize) -> bool {
    TIDY_LEFT.with(|c| {
        let left = c.get();
        let n = n as u64;
        if left < n || left == 0 {
            c.set(0);
            false
        } else {
            c.set(left - n);
            true
        }
    })
}

/// Whether the work left is gone.
pub(super) fn spent() -> bool {
    TIDY_LEFT.with(|c| c.get() == 0)
}

/// `n` lines moved (by a rewrite before them): their share of the work, eight lines a
/// step (moving a line costs about as much as a scan's step, but many are moved at
/// once); whether it was left.
fn spend_moved(n: usize) -> bool {
    spend(n / 8 + 1)
}

/// Text `t` gone over whole: its share of the work, and whether it was left.
fn spend_text(t: &str) -> bool {
    spend(t.len() / 32 + 1)
}

/// Spends `n` bytes of the work the dex's calls may do looking up the methods they call
/// (keys, overloads, the supertypes declaring them; see
/// [`crate::input::TextBudget::lookups`]): whether that much was left. Past it, a call
/// is written as one of a method not known (no casts picking it, no exceptions it
/// declares).
fn look(ctx: &Ctx, n: usize) -> bool {
    ctx.lookups.spend(n as u64)
}

/// The key of method `idx` a call names (see [`crate::hierarchy::method_key`]), while
/// the lookup work left covers it (built no longer than that).
fn call_key(ctx: &Ctx, idx: u32) -> Option<String> {
    crate::hierarchy::method_key_looked(ctx.dex, ctx.orig_types, idx, ctx.lookups)
}

/// Whether a test of types (`known`: whether Java takes it, None when not known) is to be
/// written as not taken: known not to be, or not known once the lookup work ran out (the
/// way around it is taken in any case).
fn not_taken(ctx: &Ctx, known: Option<bool>) -> bool {
    known == Some(false) || known.is_none() && ctx.lookups.refused()
}

/// [`look`] as a closure of the work a walk takes.
fn work<'c>(ctx: &'c Ctx) -> impl Fn(usize) -> bool + 'c {
    move |n| look(ctx, n)
}

/// Starts the passes of one method with `work` to do (steps of their searches, each a
/// line looked at, and each 32 bytes of a whole text gone over): past it they stop, and
/// the method is written as before them. The work left before, for [`tidy_end`].
pub(super) fn tidy_begin(work: u64) -> u64 {
    TIDY_LEFT.with(|c| c.replace(work))
}

/// Puts the work left back to none started (after a class's writing stopped on a panic
/// between [`tidy_begin`] and [`tidy_end`]), so the next class is written as ever.
pub(crate) fn tidy_reset() {
    TIDY_LEFT.with(|c| c.set(u64::MAX));
}

/// Ends the passes [`tidy_begin`] started (`before`: what it gave); whether they ran
/// out of work (and so what they made is not to be used).
pub(super) fn tidy_end(before: u64) -> bool {
    TIDY_LEFT.with(|c| c.replace(before)) == 0
}

/// The work `f` takes from the text passes' (with as much as it may want).
#[cfg(test)]
fn work_of<T>(f: impl FnOnce() -> T) -> u64 {
    let all = u64::MAX / 2;
    let before = tidy_begin(all);
    let _ = f();
    all - tidy_begin(before)
}

/// A search's steps, each taking one from the work left: it ends where none is.
/// An iterator's items while work is left (see [`Steps`]).
type Stepped<I> = std::iter::TakeWhile<I, fn(&<I as Iterator>::Item) -> bool>;

trait Steps: Iterator + Sized {
    fn steps(self) -> Stepped<Self> {
        fn step<T>(_: &T) -> bool {
            spend(1)
        }
        self.take_while(step::<Self::Item>)
    }
}

impl<I: Iterator> Steps for I {}

/// The items of `i`, each taking one from the work left (see [`Steps`]).
fn steps<I: IntoIterator>(i: I) -> Stepped<I::IntoIter> {
    i.into_iter().steps()
}

/// Most blocks and loops nested in a body written as blocks.
const NODES_DEPTH: usize = 512;

fn label(off: u32) -> String {
    format!("L{off:04x}")
}

/// Registers of an invoke or filled-new-array, in order.
pub(super) fn args(insn: &Insn) -> Vec<u32> {
    match insn.range {
        Some((start, count)) => (start..start + count as u32).collect(),
        None => insn.regs().to_vec(),
    }
}

/// Branch, switch and handler targets of the method; `None` if its switches name far
/// more targets than it has code (one large payload shared by many switches).
fn targets(code: &CodeItem) -> Option<BTreeSet<u32>> {
    let units = code.insns.len_units() as u64;
    let mut work_left = units.saturating_mul(4).saturating_add(1 << 16);
    let mut t = BTreeSet::new();
    let within = |x: i64| (0..units as i64).contains(&x).then_some(x as u32);
    for item in code.insns.iter() {
        let Ok(Item::Insn(i)) = item else { continue };
        match i.opcode {
            0x28..=0x2a | 0x32..=0x3d => {
                t.insert(i.target_offset());
            }
            0x2b | 0x2c => {
                let at = i.target_offset();
                match code.insns.payload(at) {
                    Ok(Payload::PackedSwitch { targets, .. })
                    | Ok(Payload::SparseSwitch { targets, .. }) => {
                        work_left = work_left.checked_sub(targets.len() as u64)?;
                        t.extend(
                            targets
                                .iter()
                                .filter_map(|d| within(i.offset as i64 + *d as i64)),
                        );
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    for tr in &code.tries {
        for h in tr.handlers.iter() {
            t.insert(h.addr);
        }
    }
    Some(t)
}

/// An int constant: a resource id with its name, a large one with its hex form.
pub(super) fn int_literal(ctx: &Ctx, x: i32) -> String {
    let as_id = x as u32;
    if as_id >> 24 >= 0x7f
        && let Some(rn) = ctx.resources.and_then(|n| n.r_field(as_id))
    {
        format!("{x:#x} {}", Note::Text(&super::comment_text(&rn)))
    } else if !ctx.inline && !(-9..=9).contains(&x) {
        format!("{x} {}", Note::Text(&format!("{x:#x}")))
    } else {
        format!("{x}")
    }
}

const BINOPS: [&str; 11] = ["+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>", ">>>"];
const FBINOPS: [&str; 5] = ["+", "-", "*", "/", "%"];
const IF_OPS: [&str; 6] = ["==", "!=", "<", ">=", ">", "<="];

/// Arithmetic of `opcode` in 0x90..=0xcf: operator.
fn binop(op: u8) -> &'static str {
    let k = if op >= 0xb0 { op - 0xb0 } else { op - 0x90 };
    match k {
        0x00..=0x0a => BINOPS[k as usize],
        0x0b..=0x15 => BINOPS[(k - 0x0b) as usize],
        0x16..=0x1a => FBINOPS[(k - 0x16) as usize],
        _ => FBINOPS[(k - 0x1b) as usize],
    }
}

/// The 1 and 0 of the type conversion `op` (from int) gives: of `long`, `float` and
/// `double`; of `byte`, `char` and `short`, int's (their variables are of int, and
/// what reads them as the narrow type casts them).
fn bool_conversion(op: u8) -> Option<(&'static str, &'static str)> {
    match op {
        0x81 => Some(("1L", "0L")),
        0x82 => Some(("1.0f", "0.0f")),
        0x83 => Some(("1.0d", "0.0d")),
        0x8d..=0x8f => Some(("1", "0")),
        _ => None,
    }
}

const UNOPS: [&str; 21] = [
    "-",
    "~",
    "-",
    "~",
    "-",
    "-",
    "(long) ",
    "(float) ",
    "(double) ",
    "(int) ",
    "(float) ",
    "(double) ",
    "(int) ",
    "(long) ",
    "(double) ",
    "(int) ",
    "(long) ",
    "(float) ",
    "(byte) ",
    "(char) ",
    "(short) ",
];

/// Whether `text` names `name` as a whole word.
fn mentions(text: &str, name: &str) -> bool {
    // (Out of work: as if it does, keeping what it would.)
    if !spend_text(text) {
        return true;
    }
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    text.match_indices(name).any(|(at, _)| {
        let before = text.get(..at).and_then(|t| t.chars().next_back());
        let after = text.get(at + name.len()..).and_then(|t| t.chars().next());
        !before.is_some_and(word) && !after.is_some_and(word)
    })
}

/// Changes to a body for an enum's constants (see `enums`): instructions left out,
/// reads of the array of the constants written as `values()`, and a constructor call
/// written without its first two arguments (the name and ordinal).
#[derive(Default)]
pub struct Edit {
    pub skip: std::collections::HashSet<u32>,
    pub values_at: std::collections::HashSet<u32>,
    /// `new` instructions written as a read of a constant's field (by index).
    pub loads: std::collections::HashMap<u32, u32>,
    pub drop_two: Option<u32>,
    /// An inner class's outer instance left implicit (see `outer`): the field holding
    /// it, stored by constructors (left out) and read as `Outer.this`, and the outer
    /// class as written and by raw name; `this(...)` is written without it, and so is
    /// `super(...)` of an inner class of the same outer class that is handed it.
    pub outer: Option<(Box<str>, String, Box<str>)>,
}

/// Writes the body of a method in simple mode. Returns the instruction count and a decode
/// error, if decoding stopped early. `generic_ret`: the method's return type is generic.
/// `renames` gets the names (old, wanted) its variables take from the local variable
/// table (restructure mode), for [`renamed_keeping`] once the body is final; `debug` the old
/// names of those named by that table. `own`: the class as written when no type
/// variable is in scope there (`this` is of that type).
#[allow(clippy::too_many_arguments)]
pub fn write_body(
    ctx: &Ctx,
    code: &CodeItem,
    method: u32,
    params: &[(u32, String)],
    this_reg: Option<u32>,
    class_raw: &str,
    own: Option<&str>,
    super_raw: Option<&str>,
    events: &[(u32, Event)],
    edit: Option<&Edit>,
    helpers: Option<&std::cell::RefCell<Vec<String>>>,
    thrown: &mut Vec<Thrown>,
    generic_ret: bool,
    renames: &mut Vec<(String, String)>,
    debug: &mut HashSet<String>,
    out: &mut String,
    stats: &mut super::Stats,
) -> (u64, Option<crate::dex::reader::ReadError>) {
    let Some(targets) = targets(code) else {
        return (
            0,
            Some(crate::dex::reader::ReadError {
                offset: code.insns.file_offset,
                kind: crate::DexErrorKind::SwitchTargetsTooMany,
            }),
        );
    };
    let mut lines: Vec<Line> = Vec::new();
    // The methods the instructions call, for `raw_uses`.
    let mut calls: Vec<Called> = Vec::new();
    // Whether `calls` has every call (none left out for the lookup work): what tells
    // overloads apart needs them all.
    let mut calls_whole = true;
    let mut jumps: HashMap<u32, Jump> = HashMap::new();
    let mut copy_after_branch = false;
    // Per handler offset, the variable taking its caught exception.
    let mut caught: HashMap<u32, String> = HashMap::new();
    // Offsets of `new`s folded into their constructor call.
    let mut folded: HashSet<u32> = Default::default();
    let mut head = String::new();
    let typed = super::typed::build(ctx, code, method, this_reg.is_none(), params);
    let var = |offset: u32, reg: u32, def: bool| -> String {
        match typed
            .as_ref()
            .and_then(|t| t.name(ctx, offset, reg, def, None))
        {
            Some(n) => n,
            None => format!("v{reg}"),
        }
    };
    // A call argument by its position among the call's registers.
    let arg = |offset: u32, reg: u32, slot: usize| -> String {
        match typed
            .as_ref()
            .and_then(|t| t.name(ctx, offset, reg, false, Some(slot)))
        {
            Some(n) => n,
            None => format!("v{reg}"),
        }
    };
    // The outer class as written when field `idx` holds this inner class's outer
    // instance (see `Edit::outer`).
    let outer_field = |idx: u32| -> Option<&str> {
        let (name, outer, _) = edit.and_then(|e| e.outer.as_ref())?;
        let f = ctx.dex.field(idx).ok()?;
        (ctx.raw_ty(f.class) == class_raw && ctx.dex.string(f.name).ok()?.as_ref() == &**name)
            .then_some(outer.as_str())
    };
    // An outer instance for `outer.new` or `outer.super`: a null one cast to its class.
    let outer_arg = |first: Option<&String>, o: &super::outer::OuterThis| -> String {
        match first.map(String::as_str) {
            Some("null") | None => format!("(({}) null)", ctx.names.display(&o.outer)),
            Some(x) => x.to_string(),
        }
    };
    // Declared types of the parameters by their names (`this` not among them).
    let param_ty: HashMap<&str, String> = params
        .iter()
        .filter(|(r, _)| Some(*r) != this_reg)
        .map(|(_, n)| n.as_str())
        .zip(
            param_types(ctx, method, usize::MAX)
                .into_iter()
                .map(str::to_string),
        )
        .collect();
    // An operand `text` (register `reg` read at `offset`) going where a `want` value
    // goes: cast when `want` is byte, short or char and the operand's variable is a wider
    // or other integral one. A store truncates as the cast does, and the verifier keeps
    // a passed value in range; a returned one it does not check, so code no Java compiler
    // made may return a value out of range, which the cast (needed to compile) cuts. A
    // literal is cast as a call argument (`call`) or out of range: elsewhere a constant
    // in range converts by itself. Booleans and integral values: [`bool_int`].
    let narrow = |want: &str, offset: u32, reg: u32, text: String, site: Site| -> String {
        let call = site == Site::Call;
        let have = typed
            .as_ref()
            .and_then(|t| t.type_at(offset, reg))
            .or_else(|| param_ty.get(text.as_str()).map(String::as_str));
        if let Some(t) = bool_int(want, have, &text, site == Site::Store) {
            return t;
        }
        let literal = text
            .strip_prefix('-')
            .unwrap_or(&text)
            .starts_with(|c: char| c.is_ascii_digit());
        if !matches!(want, "byte" | "short" | "char") {
            return text;
        }
        let cast = if literal {
            call || !literal_fits(&text, want)
        } else {
            have.is_some_and(|have| {
                matches!(have, "int" | "short" | "char" | "byte")
                    && have != want
                    && !(have == "byte" && want == "short")
            })
        };
        if cast {
            format!("({want}) {text}")
        } else {
            text
        }
    };
    // The declared type of an operand or result (`text` names a parameter when the body
    // has no variable for it).
    let ty_of = |offset: u32, reg: u32, text: &str, def: bool| -> Option<String> {
        typed
            .as_ref()
            .and_then(|t| t.type_of(offset, reg, def))
            .or_else(|| param_ty.get(text).map(String::as_str))
            .map(str::to_string)
    };
    let ret_raw = ctx
        .dex
        .method(method)
        .and_then(|m| ctx.dex.proto(m.proto))
        .map(|p| ctx.raw_ty(p.return_type).to_string())
        .unwrap_or_default();
    // Whether the value an instruction writes in a register is read only as a boolean
    // (see [`bool_expr`]).
    // Whether a call takes a boolean at register slot `j` of its reads (the receiver
    // first, a long or double two slots).
    let arg_boolean = |insn: &crate::dex::insn::Insn, j: usize| {
        // Slot `j` is of one of the first `j + 1` parameters.
        let mut slots: Vec<&str> = Vec::new();
        if !matches!(insn.opcode, 0x71 | 0x77) {
            slots.push("");
        }
        for t in param_types(ctx, insn.index, j.saturating_add(1)) {
            if matches!(t, "long" | "double") {
                slots.push("");
            }
            slots.push(t);
        }
        slots.get(j).is_some_and(|t| *t == "boolean")
    };
    let boolean_only = |offset: u32, r: u32| {
        typed
            .as_ref()
            .is_some_and(|t| t.boolean_only(offset, r, &arg_boolean))
    };
    let empty: HashMap<u32, Vec<String>> = HashMap::new();
    let (before, after) = match &typed {
        Some(t) => (&t.before, &t.after),
        None => (&empty, &empty),
    };
    let copies = |at: &HashMap<u32, Vec<String>>, offset: u32| -> String {
        let mut t = String::new();
        for c in at.get(&offset).map(Vec::as_slice).unwrap_or(&[]) {
            let _ = writeln!(t, "        {c}");
        }
        t
    };
    match &typed {
        Some(t) => {
            stats.typed_methods += 1;
            stats.flow_mismatches += u64::from(t.flow_mismatch);
            stats.copies += t.copies as u64;
            stats.object_vars += t.objects as u64;
            let mut text = String::new();
            for c in t.decls.iter().chain(&t.entry) {
                let _ = writeln!(text, "        {c}");
            }
            head = text;
        }
        None => stats.register_methods += 1,
    }
    let mut count = 0u64;
    let mut failed = None;
    let items: Vec<_> = code.insns.iter().collect();
    // Register -> index of the line holding its pending `new T`.
    let mut pending_new: std::collections::HashMap<u32, (usize, String)> = Default::default();
    // Constructor calls written on a variable (`X.<init>(...); /* T */`) and the
    // expression a folded `new` would have been (`new T(...)`, `outer.new T(...)`).
    let mut late_calls: std::collections::HashMap<String, Option<String>> = Default::default();
    let mut skip_next = false;
    // The last `new` array: register, line, statement, type and size text.
    let mut array_new: Option<(u32, usize, String, String, String)> = None;
    let mut next_event = 0;
    let mut line_no: Option<u32> = None;
    // Try ranges whose start and end comments were written.
    let mut opened = vec![false; code.tries.len()];
    let mut closed = vec![false; code.tries.len()];
    // Try ranges starting and ending at an offset, and the types caught at a handler
    // offset (each once): looked up per instruction instead of scanning every range.
    let mut starts: HashMap<u32, Vec<usize>> = HashMap::new();
    let mut ends: HashMap<u32, Vec<usize>> = HashMap::new();
    let mut catches: HashMap<u32, Vec<&str>> = HashMap::new();
    let mut seen_catch: HashSet<(u32, &str)> = HashSet::new();
    for (ti, tr) in code.tries.iter().enumerate() {
        starts.entry(tr.start).or_default().push(ti);
        ends.entry(tr.start.saturating_add(u32::from(tr.count)))
            .or_default()
            .push(ti);
        for h in tr.handlers.iter() {
            let t = h.type_.map(|i| ctx.ty(i)).unwrap_or("Throwable");
            if seen_catch.insert((h.addr, t)) {
                catches.entry(h.addr).or_default().push(t);
            }
        }
    }
    // Text this body may take; checked before each instruction and while its comments
    // (handlers, try ranges, debug events) are written.
    let room = ctx.method_limit.min(ctx.limit.saturating_sub(out.len()));
    let (mut counted, mut text_len) = (0usize, head.len());
    for (k, item) in items.iter().enumerate() {
        text_len += lines[counted..].iter().map(|l| l.text.len()).sum::<usize>();
        counted = lines.len();
        if text_len >= room {
            failed = Some(crate::dex::reader::ReadError {
                offset: code.insns.file_offset,
                kind: crate::DexErrorKind::BodyTooLarge,
            });
            break;
        }
        let insn = match item {
            Ok(Item::Insn(i)) => *i,
            Ok(Item::Payload(..)) => continue,
            Err(e) => {
                failed = Some(*e);
                break;
            }
        };
        count += 1;
        let mut pre = String::new();
        let mut drop: Vec<(usize, usize)> = Vec::new();
        // Copies here may read an allocation: it stays where it is.
        if typed.as_ref().is_some_and(|t| t.copies_at(insn.offset)) {
            pending_new.clear();
        }
        if targets.contains(&insn.offset) {
            // A label ends any `new` folding: control may join here.
            pending_new.clear();
            let _ = writeln!(pre, "    {}:", label(insn.offset));
            // Handler entry: each caught type once, although several ranges share it.
            for t in catches.get(&insn.offset).map(Vec::as_slice).unwrap_or(&[]) {
                if text_len + pre.len() >= room {
                    break;
                }
                let _ = writeln!(pre, "        {}", Note::Catch(&super::comment_text(t)));
            }
            // The label and caught types: a `catch` says them when written as blocks.
            drop.push((0, pre.len()));
        }
        let (here_start, here_end) = (starts.get(&insn.offset), ends.get(&insn.offset));
        // A `new` is not folded into a constructor call across a try boundary.
        if here_start.is_some() || here_end.is_some() {
            pending_new.clear();
        }
        // Ranges in their order, as before: each one's start, then its end.
        let mut here: Vec<usize> = here_start
            .into_iter()
            .chain(here_end)
            .flatten()
            .copied()
            .collect();
        here.sort_unstable();
        here.dedup();
        for ti in here {
            if text_len + pre.len() >= room {
                break;
            }
            let tr = &code.tries[ti];
            let at = pre.len();
            if tr.start == insn.offset {
                opened[ti] = true;
                let _ = write!(pre, "        {}", Note::TryStart);
                for (j, h) in tr.handlers.iter().enumerate() {
                    if text_len + pre.len() >= room {
                        break;
                    }
                    if j > 0 {
                        pre.push_str(", ");
                    }
                    let _ = write!(
                        pre,
                        "{} -> {}",
                        super::comment_text(h.type_.map(|i| ctx.ty(i)).unwrap_or("*")),
                        label(h.addr)
                    );
                }
                pre.push_str(")\n");
            }
            if tr.start.saturating_add(u32::from(tr.count)) == insn.offset && opened[ti] {
                closed[ti] = true;
                let _ = writeln!(pre, "        {}", Note::TryEnd);
            }
            if pre.len() > at {
                drop.push((at, pre.len()));
            }
        }
        while let Some((addr, ev)) = events.get(next_event) {
            if *addr > insn.offset || text_len + pre.len() >= room {
                break;
            }
            next_event += 1;
            debug_event(ctx, ev, &mut line_no, &mut pre);
        }
        if text_len + pre.len() >= room {
            failed = Some(crate::dex::reader::ReadError {
                offset: code.insns.file_offset + insn.offset as usize * 2,
                kind: crate::DexErrorKind::BodyTooLarge,
            });
            break;
        }
        if skip_next {
            skip_next = false;
            // The statement went with the call before it; its copies follow that.
            pre.push_str(&copies(before, insn.offset));
            pre.push_str(&copies(after, insn.offset));
            if !pre.is_empty() {
                let end = pre.len();
                lines.push(Line {
                    offset: insn.offset,
                    text: pre,
                    drop,
                    stmt: (end, end),
                });
            }
            continue;
        }
        // A following move-result receives the value of this call.
        let result_reg = match items.get(k + 1) {
            Some(Ok(Item::Insn(n)))
                if matches!(n.opcode, 0x0a..=0x0c) && !targets.contains(&n.offset) =>
            {
                n.regs().first().map(|&x| (x, n.offset))
            }
            _ => None,
        };
        // A register read before its constructor call keeps the uninitialized `new`
        // where it is: moving the allocation past the read would change what is read.
        if !pending_new.is_empty() {
            let init_call = matches!(insn.opcode, 0x70 | 0x76)
                && ctx
                    .dex
                    .method(insn.index)
                    .ok()
                    .and_then(|m| ctx.dex.string(m.name).ok())
                    .is_some_and(|n| n == "<init>");
            for (j, reg) in args(&insn).iter().enumerate() {
                if !(init_call && j == 0) && insn.opcode != 0x22 {
                    pending_new.remove(reg);
                }
            }
        }
        let mut s = String::new();
        let mut jump: Option<JumpKind> = None;
        let r = insn.regs();
        // Operands by their variables (registers where the body has none).
        let reg = |i: usize| r.get(i).copied().unwrap_or(0);
        let u = |i: usize| var(insn.offset, reg(i), false);
        let d = |i: usize| var(insn.offset, reg(i), true);
        // The receiver is `this`: by value from the IR (its register may have been
        // overwritten, or `this` moved to another), else (no IR, or code it did not
        // reach) by register.
        let is_this = |rc: u32| match (&typed, this_reg) {
            (Some(x), Some(t)) => x
                .is_param(insn.offset, rc, t)
                .unwrap_or(Some(rc) == this_reg),
            _ => Some(rc) == this_reg,
        };
        // Registers written by this instruction end `new` folding for them.
        let mut fold_line: Option<usize> = None;
        // A `new` array just before, for a `fill-array-data` to fold into.
        let array_before = array_new.take();
        match insn.opcode {
            // An enum constant made by Java: its register read as the constant.
            0x22 if let Some(&f) = edit.and_then(|e| e.loads.get(&insn.offset)) => {
                let _ = write!(s, "{} = {};", d(0), static_field(ctx, f));
            }
            _ if edit.is_some_and(|e| e.skip.contains(&insn.offset)) => {}
            // An inner class's outer instance: stored by Java, read as `Outer.this`.
            0x5b if outer_field(insn.index).is_some() => {}
            0x54 if outer_field(insn.index).is_some() => {
                if let Some(o) = outer_field(insn.index) {
                    let _ = write!(s, "{} = {o}.this;", d(0));
                }
            }
            // The array of an enum's constants: `values()`, Java's own.
            0x62 if edit.is_some_and(|e| e.values_at.contains(&insn.offset)) => {
                let owner = ctx
                    .dex
                    .field(insn.index)
                    .map(|f| ctx.ty(f.class))
                    .unwrap_or_default();
                let _ = write!(s, "{} = {owner}.values();", d(0));
            }
            0x71 if edit.is_some_and(|e| e.values_at.contains(&insn.offset)) => {
                if let Some(rr) = result_reg {
                    let (_, owner, _) = method_parts(ctx, insn.index, 0);
                    let _ = write!(s, "{} = {}.values();", var(rr.1, rr.0, true), owner.1);
                    skip_next = true;
                }
            }
            0x00 => {}
            // A literal moved or loaded: written where it is read, or assigned to the
            // variable a phi gives it.
            0x01..=0x09 | 0x12..=0x19
                if let Some(l) = typed
                    .as_ref()
                    .and_then(|t| t.literal_def(ctx, insn.offset, reg(0))) =>
            {
                if let super::typed::LiteralDef::Assign(text) = l {
                    s.push_str(&text);
                }
            }
            0x01..=0x09 => {
                let _ = write!(s, "{} = {};", d(0), u(1));
            }
            0x0a..=0x0c => {
                let _ = write!(s, "{} = {};", d(0), Note::MoveResult);
            }
            0x0d => {
                let _ = write!(s, "{} = {};", d(0), Note::CaughtException);
            }
            0x0e => s.push_str("return;"),
            0x0f..=0x11 => {
                let v = narrow(&ret_raw, insn.offset, reg(0), u(0), Site::Return);
                let _ = write!(s, "return {v};");
            }
            0x12..=0x19 => {
                let wide = insn.opcode >= 0x16;
                let _ = write!(s, "{} = ", d(0));
                if wide {
                    let _ = write!(s, "{}L", insn.literal);
                } else {
                    s.push_str(&int_literal(ctx, insn.literal as i32));
                }
                s.push(';');
            }
            0x1a | 0x1b => {
                let _ = write!(s, "{} = ", d(0));
                ctx.string_lit(&mut s, insn.index);
                s.push(';');
            }
            0x1c => {
                let _ = write!(s, "{} = {}.class;", d(0), ctx.ty(insn.index));
            }
            0x1d => {
                let _ = write!(s, "monitor_enter({});", u(0));
            }
            0x1e => {
                let _ = write!(s, "monitor_exit({});", u(0));
            }
            0x1f => {
                // A cast Java does not take from the value's type (an interface to a final
                // class not implementing it, two unrelated classes): through `Object`, as
                // the instruction checks the value whatever it was.
                let to = ctx.raw_ty(insn.index);
                let from = typed
                    .as_ref()
                    .and_then(|t| t.raw_type_at(insn.offset, reg(0)));
                // With the lookup work out, through `Object` too: Java takes that cast
                // whatever the value's type.
                let via = match from {
                    // Named in full, as any type here (a class of the package may be named
                    // `Object`; restructure mode shortens it where nothing clashes).
                    Some(f) if not_taken(ctx, ctx.hierarchy.castable_within(f, to, &work(ctx))) => {
                        "(java.lang.Object) "
                    }
                    _ => "",
                };
                let _ = write!(s, "{} = ({}) {via}{};", d(0), ctx.ty(insn.index), u(0));
            }
            0x20 => {
                let _ = write!(s, "{} = {} instanceof {};", d(0), u(1), ctx.ty(insn.index));
            }
            0x21 => {
                let _ = write!(s, "{} = {}.length;", d(0), u(1));
            }
            0x22 => {
                let t = ctx.ty(insn.index).to_string();
                let _ = write!(s, "{} = new {t}(); {}", d(0), Note::NotInitialized);
                fold_line = Some(r[0] as usize);
                pending_new.insert(r[0], (lines.len(), t));
            }
            0x23 => {
                // `int[][]` with size v1: `new int[v1][]`.
                let t = ctx.ty(insn.index);
                let base = t.trim_end_matches("[]");
                let dims = (t.len() - base.len()) / 2;
                let rest = "[]".repeat(dims.saturating_sub(1));
                let _ = write!(s, "{} = new {base}[{}]{rest};", d(0), u(1));
                array_new = Some((reg(0), lines.len(), s.clone(), t.to_string(), u(1)));
            }
            0x24 | 0x25 => {
                let t = ctx.ty(insn.index);
                let a: Vec<String> = args(&insn)
                    .iter()
                    .enumerate()
                    .map(|(j, x)| arg(insn.offset, *x, j))
                    .collect();
                if let Some(rr) = result_reg {
                    let _ = write!(s, "{} = ", var(rr.1, rr.0, true));
                    skip_next = true;
                }
                let _ = write!(s, "new {t}{{{}}};", a.join(", "));
            }
            0x26 => {
                let payload = code.insns.payload(insn.target_offset());
                // The array's type: from its `new` just before, else its variable.
                let new_before = array_before.filter(|a| a.0 == reg(0));
                let ty = match &new_before {
                    Some(a) => Some(a.3.clone()),
                    None => typed
                        .as_ref()
                        .and_then(|t| t.type_at(insn.offset, reg(0)))
                        .map(str::to_string),
                };
                let items = match &payload {
                    Ok(Payload::FillArrayData {
                        element_width,
                        data,
                        ..
                    }) => ty.as_deref().and_then(|t| {
                        let e = t.strip_suffix("[]")?;
                        let n = data.len() / usize::from((*element_width).max(1));
                        Some((array_items(ctx, e, *element_width, data)?, n))
                    }),
                    _ => None,
                };
                match (items, ty) {
                    (Some((items, n)), Some(t)) => {
                        // Right after `x = new T[n];` (n the item count, nothing joining
                        // in between): `x = new T[]{...};`.
                        let mut done = false;
                        if let Some((_, at_line, old, _, size)) = &new_before
                            && *size == n.to_string()
                            && !targets.contains(&insn.offset)
                            // No try range starts or ends between them.
                            && !starts.contains_key(&insn.offset)
                            && !ends.contains_key(&insn.offset)
                            && let Some(eq) = old.find(" = new ")
                            && let Some(l) = lines.get_mut(*at_line)
                            && let Some(at) = l.text.find(old.as_str())
                        {
                            let new = format!("{} = new {t}{{{items}}};", &old[..eq]);
                            l.text.replace_range(at..at + old.len(), &new);
                            let (s0, s1) = l.stmt;
                            if at >= s0 && at + old.len() <= s1 {
                                l.stmt = (s0, s1 + new.len() - old.len());
                            }
                            folded.insert(insn.offset);
                            done = true;
                        }
                        if !done {
                            let e = t.strip_suffix("[]").unwrap_or(&t);
                            let _ = write!(
                                s,
                                "java.lang.System.arraycopy(new {e}[]{{{items}}}, 0, {}, 0, {n});",
                                u(0)
                            );
                        }
                    }
                    _ => {
                        let _ = write!(s, "fill_array_data({}, ", u(0));
                        match payload {
                            Ok(Payload::FillArrayData {
                                element_width,
                                data,
                                ..
                            }) => {
                                s.push('{');
                                for (k, chunk) in
                                    data.chunks(element_width.max(1) as usize).enumerate()
                                {
                                    let x =
                                        chunk.iter().rev().fold(0u64, |a, &b| (a << 8) | b as u64);
                                    let _ = write!(s, "{}{x:#x}", if k > 0 { ", " } else { "" });
                                }
                                s.push_str("});");
                            }
                            _ => {
                                let _ = write!(s, "{});", Note::BadPayload(None));
                            }
                        }
                    }
                }
            }
            0x27 => {
                let _ = write!(s, "throw {};", u(0));
            }
            0x28..=0x2a => {
                let _ = write!(s, "goto {};", label(insn.target_offset()));
                jump = Some(JumpKind::Goto);
            }
            0x2b | 0x2c => {
                let head = format!("switch ({})", u(0));
                let _ = write!(s, "{head} {{");
                let base = insn.offset as i64;
                let mut cases = Vec::new();
                match code.insns.payload(insn.target_offset()) {
                    Ok(Payload::PackedSwitch { first_key, targets }) => {
                        for (k, t) in targets.iter().enumerate() {
                            cases.push((first_key as i64 + k as i64, (base + *t as i64) as u32));
                            let _ = write!(
                                s,
                                " case {}: goto {};",
                                first_key as i64 + k as i64,
                                label((base + *t as i64) as u32)
                            );
                        }
                    }
                    Ok(Payload::SparseSwitch { keys, targets }) => {
                        for (key, t) in keys.iter().zip(&targets) {
                            cases.push((*key as i64, (base + *t as i64) as u32));
                            let _ = write!(
                                s,
                                " case {key}: goto {};",
                                label((base + *t as i64) as u32)
                            );
                        }
                    }
                    _ => {
                        let _ = write!(s, " {}", Note::BadPayload(None));
                    }
                }
                s.push_str(" }");
                jump = Some(JumpKind::Switch(head, cases));
            }
            0x2d..=0x31 => {
                // Exactly the instruction's result: a NaN gives -1 (cmpl) or 1 (cmpg).
                let (a, b) = (u(1), u(2));
                let _ = match insn.opcode {
                    0x31 => write!(s, "{} = java.lang.Long.compare({a}, {b});", d(0)),
                    0x2d | 0x2f => write!(s, "{} = {a} > {b} ? 1 : {a} == {b} ? 0 : -1;", d(0)),
                    _ => write!(s, "{} = {a} < {b} ? -1 : {a} == {b} ? 0 : 1;", d(0)),
                };
            }
            0x32..=0x37 => {
                let k = (insn.opcode - 0x32) as usize;
                let test = |op: &str| format!("if ({} {op} {})", u(0), u(1));
                let cond = test(IF_OPS[k]);
                let _ = write!(s, "{cond} goto {};", label(insn.target_offset()));
                jump = Some(JumpKind::If(
                    cond,
                    test(IF_OPS[k ^ 1]),
                    insn.target_offset(),
                ));
            }
            0x38..=0x3d => {
                let k = (insn.opcode - 0x38) as usize;
                let zero = typed.as_ref().map_or("0", |t| t.zero(insn.offset, reg(0)));
                let test = |op: &str| format!("if ({} {op} {zero})", u(0));
                let cond = test(IF_OPS[k]);
                let _ = write!(s, "{cond} goto {};", label(insn.target_offset()));
                jump = Some(JumpKind::If(
                    cond,
                    test(IF_OPS[k ^ 1]),
                    insn.target_offset(),
                ));
            }
            0x44..=0x4a => {
                let _ = write!(s, "{} = {}[{}];", d(0), u(1), u(2));
            }
            0x4b..=0x51 => {
                let want = match insn.opcode {
                    0x4b => "int",
                    0x4e => "boolean",
                    0x4f => "byte",
                    0x50 => "char",
                    0x51 => "short",
                    _ => "",
                };
                let v = narrow(want, insn.offset, reg(0), u(0), Site::Store);
                // A reference of a type Java does not store in the array's elements (one
                // the verifier lets through, the store checking it as it runs): through
                // `Object[]`, whose store checks the same; a cast of the value would throw
                // another exception. With the lookup work out, so too: Java takes that
                // store whatever the value's type.
                let raw = |r: u32| typed.as_ref().and_then(|t| t.raw_type_at(insn.offset, r));
                let elem = raw(reg(1)).and_then(|a| a.strip_suffix("[]"));
                let wide = insn.opcode == 0x4d
                    && matches!(
                        (raw(reg(0)), elem),
                        (Some(v), Some(e))
                            if not_taken(ctx, ctx.hierarchy.assignable_within(v, e, &work(ctx)))
                    );
                if wide {
                    let _ = write!(s, "((java.lang.Object[]) {})[{}] = {v};", u(1), u(2));
                } else {
                    let _ = write!(s, "{}[{}] = {v};", u(1), u(2));
                }
            }
            0x52..=0x58 => {
                let _ = write!(s, "{} = {}.{};", d(0), u(1), field_name(ctx, insn.index));
            }
            0x59..=0x5f => {
                let v = narrow(
                    &field_raw(ctx, insn.index),
                    insn.offset,
                    reg(0),
                    u(0),
                    Site::Store,
                );
                let _ = write!(s, "{}.{} = {v};", u(1), field_name(ctx, insn.index));
            }
            0x60..=0x66 => {
                let _ = write!(s, "{} = {};", d(0), static_field(ctx, insn.index));
            }
            0x67..=0x6d => {
                // A field of this class by its name (a `final` one may be set no other
                // way), unless a variable or parameter hides it.
                let field = match ctx.dex.field(insn.index) {
                    Ok(f) if ctx.raw_ty(f.class) == class_raw => {
                        let name = field_name(ctx, insn.index);
                        let hidden = params.iter().any(|(_, p)| *p == name)
                            || typed.as_ref().map_or_else(
                                // Registers are named `v<n>`.
                                || {
                                    name.strip_prefix('v').is_some_and(|d| {
                                        !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())
                                    })
                                },
                                |t| t.has_name(&name),
                            );
                        if hidden {
                            static_field(ctx, insn.index)
                        } else {
                            name
                        }
                    }
                    _ => static_field(ctx, insn.index),
                };
                let v = narrow(
                    &field_raw(ctx, insn.index),
                    insn.offset,
                    reg(0),
                    u(0),
                    Site::Store,
                );
                let _ = write!(s, "{field} = {v};");
            }
            0x6e..=0x72 | 0x74..=0x78 => {
                let kind = if insn.opcode >= 0x74 {
                    insn.opcode - 0x74
                } else {
                    insn.opcode - 0x6e
                };
                let regs = args(&insn);
                // No more parameters than registers passed, and one past: a method taking
                // more is no call this makes.
                let most = regs.len().saturating_add(1);
                let (name, owner, wide) = method_parts(ctx, insn.index, most);
                if let Ok(m) = ctx.dex.method(insn.index)
                    && let Ok(p) = ctx.dex.proto(m.proto)
                    && let Ok(l) = ctx.dex.type_list_head(p.parameters_off, most)
                    // Its types' names copied: taken from the lookup work.
                    && look(
                        ctx,
                        l.iter().map(|t| ctx.ty(*t).len()).sum::<usize>()
                            + ctx.ty(p.return_type).len(),
                    )
                {
                    let ps = l.iter().map(|t| ctx.ty(*t).to_string()).collect();
                    let called = match name.as_str() {
                        "<init>" => format!("<init> {}", ctx.ty(m.class)),
                        _ => name.clone(),
                    };
                    calls.push((called, ps, ctx.ty(p.return_type).to_string()));
                } else {
                    calls_whole = false;
                }
                // Receiver, then one or two registers per parameter.
                let mut it = regs.iter().enumerate();
                let recv = if kind == 3 {
                    None
                } else {
                    it.next().map(|(_, &x)| x)
                };
                let mut a = Vec::new();
                // Each argument's register.
                let mut arg_regs: Vec<u32> = Vec::new();
                let param_raw = param_types(ctx, insn.index, most);
                for (k, w) in wide.iter().enumerate() {
                    if let Some((j, x)) = it.next() {
                        arg_regs.push(*x);
                        let want = param_raw.get(k).copied().unwrap_or("");
                        a.push(narrow(
                            want,
                            insn.offset,
                            *x,
                            arg(insn.offset, *x, j),
                            Site::Call,
                        ));
                    }
                    if *w {
                        it.next();
                    }
                }
                // Restructure mode: the other methods Java could take for this call: of
                // its name and number of parameters, members of the receiver's type as
                // written (the class the instruction names, or a subtype of it the
                // receiver's variable has) the calling class can access.
                let others: Vec<Box<str>> = if ctx.inline && !a.is_empty() {
                    other_overloads(
                        ctx,
                        class_raw,
                        insn.index,
                        &owner.0,
                        kind,
                        recv.and_then(|r| {
                            typed.as_ref().and_then(|t| t.raw_type_at(insn.offset, r))
                        }),
                    )
                } else {
                    Vec::new()
                };
                // Restructure mode: `null` passed where the method has overloads of as many
                // parameters, cast to the type of the one the instructions call, which Java
                // then picks (a bare `null` fits each, so the call may be ambiguous or
                // pick another).
                if !others.is_empty() && a.iter().any(|x| x == "null") {
                    for (k, x) in a.iter_mut().enumerate() {
                        if x == "null"
                            && let Some(t) = null_cast(ctx, class_raw, insn.index, k)
                        {
                            *x = format!("({t}) null");
                        }
                    }
                }
                // Restructure mode: other arguments whose types fit more than one such
                // overload (Java would find the call ambiguous, or pick another): each of
                // another type than the parameter's cast to it, as `null` is.
                if !others.is_empty() && arg_regs.len() == a.len() {
                    let types: Vec<Option<String>> = a
                        .iter()
                        .zip(&arg_regs)
                        .enumerate()
                        .map(|(k, (x, &r))| {
                            if x == "null" {
                                return None;
                            }
                            // A `null` cast to its parameter's type is of that type.
                            if x.ends_with(") null") {
                                return param_raw.get(k).map(|s| s.to_string());
                            }
                            Some(
                                typed
                                    .as_ref()
                                    .and_then(|t| t.raw_type_at(insn.offset, r))
                                    .or_else(|| param_raw.get(k).copied())
                                    .unwrap_or("")
                                    .to_string(),
                            )
                        })
                        .collect();
                    for (k, t) in overload_casts(ctx, class_raw, insn.index, &others, &types) {
                        if let Some(x) = a.get_mut(k) {
                            *x = format!("({t}) {x}");
                        }
                    }
                }
                let call_args = if edit.is_some_and(|e| e.drop_two == Some(insn.offset)) {
                    a.get(2..).unwrap_or_default().join(", ")
                } else {
                    a.join(", ")
                };
                if let Some(rr) = result_reg {
                    let _ = write!(s, "{} = ", var(rr.1, rr.0, true));
                    skip_next = true;
                }
                let raw_owner = owner.0;
                match (kind, recv) {
                    // invoke-direct <init>: a constructor call.
                    (2, Some(rc)) if name == "<init>" => {
                        // The `new` expression of type `t` this call makes: an inner class
                        // made for its outer instance written Java's way.
                        let made = |t: &str| match ctx.outer_this.get(raw_owner.as_str()) {
                            Some(o) => {
                                let simple_name = t.rsplit('.').next().unwrap_or(t);
                                let diamond = if o.generic { "<>" } else { "" };
                                format!(
                                    "{}.new {simple_name}{diamond}({})",
                                    outer_arg(a.first(), o),
                                    a.get(1..).unwrap_or_default().join(", ")
                                )
                            }
                            None => format!("new {t}({call_args})"),
                        };
                        if let Some((line, t)) = pending_new.remove(&rc) {
                            // Fold into the `new` of the same register when nothing joins
                            // between them.
                            // Its statement goes, and the line's statement range with
                            // it.
                            let gone = format!(
                                "        {} = new {t}(); {}\n",
                                var(insn.offset, rc, false),
                                Note::NotInitialized
                            );
                            if let Some(l) = lines.get_mut(line)
                                && let Some(at) = l.text.find(&gone)
                            {
                                l.text.replace_range(at..at + gone.len(), "");
                                folded.insert(l.offset);
                                let (s0, s1) = l.stmt;
                                if at >= s0 && at + gone.len() <= s1 {
                                    l.stmt = (s0, s1 - gone.len());
                                }
                            }
                            let _ = write!(s, "{} = {};", var(insn.offset, rc, false), made(&t));
                        } else if is_this(rc) && Some(raw_owner.as_str()) == super_raw {
                            match ctx.outer_this.get(raw_owner.as_str()) {
                                // Its own outer instance handed to an inner class of the
                                // same outer class: Java does it by itself.
                                Some(o)
                                    if edit.and_then(|e| e.outer.as_ref()).is_some_and(
                                        |(_, w, raw)| {
                                            *raw == o.outer
                                                && a.first()
                                                    .is_some_and(|x| *x == format!("{w}.this"))
                                        },
                                    ) =>
                                {
                                    let _ = write!(
                                        s,
                                        "super({});",
                                        a.get(1..).unwrap_or_default().join(", ")
                                    );
                                }
                                // The superclass's outer instance, Java's way.
                                Some(o) => {
                                    let _ = write!(
                                        s,
                                        "{}.super({});",
                                        outer_arg(a.first(), o),
                                        a.get(1..).unwrap_or_default().join(", ")
                                    );
                                }
                                None => {
                                    let _ = write!(s, "super({call_args});");
                                }
                            }
                        } else if is_this(rc) && raw_owner == class_raw {
                            // Its own outer instance is handed on by Java.
                            let call_args = if edit.is_some_and(|e| e.outer.is_some()) {
                                a.get(1..).unwrap_or_default().join(", ")
                            } else {
                                call_args
                            };
                            let _ = write!(s, "this({call_args});");
                        } else {
                            let _ = write!(
                                s,
                                "{}.<init>({call_args}); {}",
                                var(insn.offset, rc, false),
                                Note::Text(&super::comment_text(&owner.1))
                            );
                            record_once(&mut late_calls, s.clone(), made(&owner.1));
                        }
                    }
                    // invoke-super: the superclass, or a default method of an interface.
                    (1, Some(rc)) if is_this(rc) => {
                        if Some(raw_owner.as_str()) == super_raw {
                            let _ = write!(s, "super.{name}({call_args});");
                        } else {
                            let _ = write!(s, "{}.super.{name}({call_args});", owner.1);
                        }
                    }
                    (_, Some(rc)) => {
                        let _ = write!(s, "{}.{name}({call_args});", var(insn.offset, rc, false));
                    }
                    (_, None) => {
                        let _ = write!(s, "{}.{name}({call_args});", owner.1);
                    }
                }
                // What the method called declares thrown, for the statement as written (a
                // constructor call of the class or its superclass cannot be enclosed).
                let chained = s.starts_with("super(")
                    || s.starts_with("this(")
                    || s.contains(".super(")
                    || s.contains(".<init>(");
                if !chained
                    && let Some(key) = call_key(ctx, insn.index)
                    && let Some(t) = ctx.hierarchy.throws_of(&raw_owner, &key, &|n| look(ctx, n))
                    && !t.is_empty()
                {
                    let t = t.iter().map(|r| ctx.names.display(r).into()).collect();
                    thrown.push((s.clone(), t));
                }
            }
            0x7b..=0x8f => {
                let op = UNOPS
                    .get(usize::from(insn.opcode - 0x7b))
                    .copied()
                    .unwrap_or_default();
                // A boolean converted (from int): Java converts none, so 1 or 0 of the
                // type converted to, as the boolean is (as the reference writes it).
                let one_zero = bool_conversion(insn.opcode).filter(|_| {
                    ty_of(insn.offset, reg(1), &u(1), false).as_deref() == Some("boolean")
                });
                match one_zero {
                    Some((one, zero)) => {
                        let c = u(1);
                        // A constant: its 1 or 0 alone (any other number not 0 is
                        // true).
                        let n = c.parse::<i64>().ok();
                        let v = match c.as_str() {
                            "true" => one.to_string(),
                            "false" => zero.to_string(),
                            _ if n == Some(0) => zero.to_string(),
                            _ if n.is_some() => one.to_string(),
                            _ if primary(&c) => format!("{c} ? {one} : {zero}"),
                            _ => format!("({c}) ? {one} : {zero}"),
                        };
                        let _ = write!(s, "{} = {v};", d(0));
                    }
                    None => {
                        let _ = write!(s, "{} = {op}{};", d(0), u(1));
                    }
                }
            }
            0x90..=0xcf => {
                let op = binop(insn.opcode);
                let (a, b) = if insn.opcode >= 0xb0 { (0, 1) } else { (1, 2) };
                let res = ty_of(insn.offset, reg(0), &d(0), true);
                let xt = ty_of(insn.offset, reg(a), &u(a), false);
                let yt = ty_of(insn.offset, reg(b), &u(b), false);
                // Both 0 or 1 (each integral one: see [`bool_expr`]).
                let bits = |r: usize, t: &Option<String>| {
                    !integral_ty(t)
                        || typed
                            .as_ref()
                            .is_some_and(|ty| ty.zero_one(insn.offset, reg(r)))
                };
                let bits = bits(a, &xt) && bits(b, &yt);
                let (e, plain) = bool_expr(u(a), xt, u(b), yt, &res, op);
                let e = match plain {
                    Some(p) if !bits && !boolean_only(insn.offset, reg(0)) => p,
                    _ => e,
                };
                let _ = write!(s, "{} = {e};", d(0));
            }
            0xd0..=0xe2 => {
                let lit = insn.literal;
                let op = if insn.opcode <= 0xd7 {
                    ["+", "-", "*", "/", "%", "&", "|", "^"][(insn.opcode - 0xd0) as usize]
                } else {
                    ["+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>", ">>>"]
                        [(insn.opcode - 0xd8) as usize]
                };
                let res = ty_of(insn.offset, reg(0), &d(0), true);
                let xt = ty_of(insn.offset, reg(1), &u(1), false);
                let x = bool_operand(u(1), xt.clone(), &res, op);
                if op == "-" {
                    // rsub: literal minus register.
                    let _ = write!(s, "{} = {lit} - {x};", d(0));
                } else if op == "+" && lit < 0 {
                    let _ = write!(s, "{} = {x} - {};", d(0), lit.unsigned_abs());
                } else {
                    let bits = (lit == 0 || lit == 1)
                        && (!integral_ty(&xt)
                            || typed
                                .as_ref()
                                .is_some_and(|ty| ty.zero_one(insn.offset, reg(1))));
                    let (e, plain) = bool_expr(u(1), xt, lit.to_string(), None, &res, op);
                    let e = match plain {
                        Some(p) if !bits && !boolean_only(insn.offset, reg(0)) => p,
                        _ => e,
                    };
                    let _ = write!(s, "{} = {e};", d(0));
                }
            }
            _ => {
                // invoke-polymorphic, invoke-custom, const-method-handle, const-method-type
                // and anything unusual: the raw instruction line.
                let mut raw = String::new();
                super::write_insn(ctx, &code.insns, &insn, &mut raw);
                if let Some(rr) = result_reg {
                    let _ = write!(s, "{} = ", var(rr.1, rr.0, true));
                    skip_next = true;
                }
                let text = super::comment_escaped(
                    raw.trim()
                        .trim_start_matches(|c: char| c.is_ascii_hexdigit())
                        .trim_start_matches(": "),
                );
                let _ = write!(s, "{};", Note::Text(&text));
            }
        }
        // A write to a register with a pending `new` drops it (no fold possible).
        if fold_line.is_none()
            && let Some(dst) = r.first()
            && insn.info().format != crate::dex::opcode::Format::F35c
        {
            pending_new.remove(dst);
        }
        let mut text = pre;
        text.push_str(&copies(before, insn.offset));
        // A copy after a branch has no place in blocks and loops: the body keeps goto.
        if jump.is_some() && after.contains_key(&insn.offset) {
            copy_after_branch = true;
        }
        if let Some(kind) = jump {
            jumps.insert(insn.offset, Jump { kind });
        }
        let stmt_start = text.len();
        if !s.is_empty() {
            let _ = writeln!(text, "        {s}");
        }
        let copied_after = copies(after, insn.offset);
        let copies_after_len = copied_after.len();
        text.push_str(&copied_after);
        if typed.as_ref().is_some_and(|t| t.copies_at(insn.offset)) {
            pending_new.clear();
        }
        let stmt = (stmt_start, text.len() - copies_after_len);
        // The caught exception's statement: the `catch` writes it.
        if insn.opcode == 0x0d
            && let Some(v) = typed
                .as_ref()
                .and_then(|t| t.name(ctx, insn.offset, reg(0), true, None))
        {
            caught.insert(insn.offset, v);
            drop.push(stmt);
        }
        lines.push(Line {
            offset: insn.offset,
            text,
            drop,
            stmt,
        });
    }
    // Restructure mode: a value read once, where it is read. What was there before, to
    // write when the body with them takes no blocks.
    let mut before_inline: Option<Written> = None;
    if ctx.inline
        && failed.is_none()
        && let Some(t) = typed.as_ref()
    {
        let insns = &t.cfg().insns;
        // The type a value has as Java writes its expression, by the instruction
        // computing it (`start`) and the one writing it (`def`, the move of a call's
        // result or the same): only where it is the variable's own, so that no call
        // reading it picks another overload.
        let natural = |start: u32, def: u32| -> Option<String> {
            let i = insns.get(start as usize)?;
            let op = i.opcode;
            let prim = |p: &str| Some(p.to_string());
            // The type the register read at `k` holds there (a parameter by its own).
            let read_ty = |k: usize| -> Option<String> {
                let reg = *i.regs().get(k)?;
                match t.type_at(i.offset, reg) {
                    Some(a) => Some(a.to_string()),
                    None => param_ty
                        .get(t.name(ctx, i.offset, reg, false, None)?.as_str())
                        .cloned(),
                }
            };
            // `&`, `|` and `^` of two booleans are a boolean.
            let reads = match op {
                0x95..=0x97 => Some((1, 2)),
                0xb5..=0xb7 => Some((0, 1)),
                _ => None,
            };
            if let Some((a, b)) = reads
                && read_ty(a).as_deref() == Some("boolean")
                && read_ty(b).as_deref() == Some("boolean")
            {
                return prim("boolean");
            }
            match op {
                0x1a | 0x1b => prim("java.lang.String"),
                0x1c => prim("java.lang.Class"),
                0x1f | 0x23 => Some(ctx.ty(i.index).to_string()),
                0x20 => prim("boolean"),
                0x21 | 0x2d..=0x31 => prim("int"),
                // The array's element type (a parameter has no variable typed).
                0x44..=0x4a => {
                    let reg = *i.regs().get(1)?;
                    let arr = match t.type_at(i.offset, reg) {
                        Some(a) => a.to_string(),
                        None => param_ty
                            .get(t.name(ctx, i.offset, reg, false, None)?.as_str())?
                            .clone(),
                    };
                    arr.strip_suffix("[]").map(str::to_string)
                }
                0x52..=0x58 | 0x60..=0x66 => {
                    let f = ctx.dex.field(i.index).ok()?;
                    Some(ctx.ty(f.type_).to_string())
                }
                0x6e..=0x72 | 0x74..=0x78 if def != start => {
                    let m = ctx.dex.method(i.index).ok()?;
                    let p = ctx.dex.proto(m.proto).ok()?;
                    Some(ctx.ty(p.return_type).to_string())
                }
                0x7b | 0x7c | 0x84 | 0x87 | 0x8a => prim("int"),
                0x7d | 0x7e | 0x81 | 0x88 | 0x8b => prim("long"),
                0x7f | 0x82 | 0x85 | 0x8c => prim("float"),
                0x80 | 0x83 | 0x86 | 0x89 => prim("double"),
                0x8d => prim("byte"),
                0x8e => prim("char"),
                0x8f => prim("short"),
                0x90..=0x9a | 0xb0..=0xba | 0xd0..=0xe2 => prim("int"),
                0x9b..=0xa5 | 0xbb..=0xc5 => prim("long"),
                0xa6..=0xaa | 0xc6..=0xca => prim("float"),
                0xab..=0xaf | 0xcb..=0xcf => prim("double"),
                _ => None,
            }
        };
        // A field or method of the dex declared with a generic signature.
        let generic = |i: &crate::dex::insn::Insn| {
            let member = match i.opcode {
                0x52..=0x6d => ctx.dex.field(i.index).ok().map(|f| (f.class, f.name)),
                0x6e..=0x72 | 0x74..=0x78 => {
                    ctx.dex.method(i.index).ok().map(|m| (m.class, m.name))
                }
                _ => None,
            };
            member.is_some_and(|(class, name)| {
                let (Some(owner), Ok(name)) =
                    (ctx.orig_types.get(class as usize), ctx.dex.string(name))
                else {
                    return false;
                };
                ctx.generic_members
                    .contains(format!("{owner}.{name}").as_str())
            })
        };
        let allowed = |start: u32, def: u32, reader: u32| -> bool {
            let Some(d) = insns.get(def as usize) else {
                return false;
            };
            // Java types a call or field read by its declaration, maybe generic: cast
            // from that to a class it cannot be (a raw variable could), returned where
            // the method's type is generic, or handed to a member generic (a raw
            // variable takes any type argument; see `cast_returns`).
            let plain = |n: &str| {
                !n.contains('.')
                    || n == "java.lang.String"
                    || n.strip_suffix("[]").is_some_and(|e| !e.contains('.'))
            };
            let read_by = insns.get(reader as usize).map(|x| x.opcode);
            // A thrown value: what Java says it throws is its declared type.
            if read_by == Some(0x27) {
                return false;
            }
            // A member Java types by its generic signature, where the variable (raw) did not.
            if insns.get(start as usize).is_some_and(generic) {
                return false;
            }
            // A type a type variable erases to may be one Java resolves to another (a
            // library's generic member read through a parameterized receiver,
            // `Enum.valueOf`, `toArray`): no call takes it (none picks another
            // overload) and no `==` or `instanceof` tests it (Java may find the classes
            // unrelated).
            let read_member = insns.get(start as usize).is_some_and(|i| {
                matches!(
                    i.opcode,
                    0x44..=0x4a | 0x52..=0x58 | 0x60..=0x66 | 0x6e..=0x72 | 0x74..=0x78
                )
            });
            let erased = read_member
                && natural(start, def).is_some_and(|n| {
                    matches!(
                        n.trim_end_matches("[]"),
                        "java.lang.Object"
                            | "java.lang.Enum"
                            | "java.lang.Comparable"
                            | "java.lang.Number"
                    )
                });
            if erased
                && matches!(
                    read_by,
                    Some(0x6e..=0x72 | 0x74..=0x78 | 0x32 | 0x33 | 0x20)
                )
            {
                return false;
            }
            // A polymorphic call's descriptor is its operands' types as written.
            if matches!(read_by, Some(0xfa | 0xfb)) {
                return false;
            }
            if let Some(n) = natural(start, def)
                && !plain(&n)
                && (read_by == Some(0x1f)
                    || (read_by == Some(0x11) && generic_ret)
                    || insns.get(reader as usize).is_some_and(generic))
            {
                return false;
            }
            let Some(&reg) = d.regs().first() else {
                return false;
            };
            let declared = t.type_of(d.offset, reg, true).map(|ty| match ty.find('<') {
                Some(k) => ty.get(..k).unwrap_or(ty),
                None => ty,
            });
            natural(start, def).is_some_and(|n| declared == Some(n.as_str()))
        };
        let locals = debug_locals(events, &|name, ty| {
            (
                name.and_then(|i| ctx.dex.string(i).ok())
                    .map(|c| c.into_owned()),
                ty.map(|t| ctx.ty(t).to_string()),
            )
        });
        let (named, covered) = t.debug_names(&locals);
        *renames = named;
        // The others named by their type and what writes them (parameters by type).
        let by_debug: HashSet<String> = renames.iter().map(|(o, _)| o.clone()).collect();
        debug.clone_from(&by_debug);
        // Covered by a local of another type: not named by it, but its author's still.
        debug.extend(covered);
        for (r, n) in params {
            if Some(*r) != this_reg
                && let Some(ty) = param_ty.get(n.as_str())
                && let Some(guess) = param_name(n, ty)
            {
                renames.push((n.clone(), guess));
            }
        }
        for (name, ty, defs) in t.var_info() {
            if !is_temp(&name) || by_debug.contains(&name) || ty.is_empty() {
                continue;
            }
            let from_insn = |d: u32| -> Option<String> {
                let i = insns.get(d as usize)?;
                match i.opcode {
                    // A call's result.
                    0x0a..=0x0c => {
                        let c = insns.get(d.checked_sub(1)? as usize)?;
                        if !matches!(c.opcode, 0x6e..=0x72 | 0x74..=0x78) {
                            return None;
                        }
                        let m = ctx.dex.method(c.index).ok()?;
                        let mname = ctx.dex.string(m.name).ok()?;
                        name_for_call(&mname, ctx.ty(m.class), &ty)
                    }
                    // A new object: by its class, or a class without a name by its
                    // superclass (its first interface when that is `Object`).
                    0x22 => {
                        let shown = ctx.ty(i.index);
                        let parents = ctx.hierarchy.parents(ctx.raw_ty(i.index)).unwrap_or(&[]);
                        let parent = parents
                            .iter()
                            .find(|p| &***p != "java.lang.Object")
                            .map(|p| ctx.names.display(p).into_owned());
                        name_for_new(shown, parent.as_deref())
                    }
                    0x21 => Some("length".into()),
                    _ => None,
                }
            };
            // A name not valid in Java (a mangled method or class name) is passed over.
            let guess = defs
                .iter()
                .find_map(|&d| from_insn(d).filter(|g| valid_name(g)))
                .unwrap_or_else(|| name_for_type(&ty));
            if valid_name(&guess) {
                renames.push((name, guess));
            }
        }
        // A variable the code named stays (as its author wrote it).
        let mut refused: HashSet<u32> = t.values_of(debug);
        // Each failed value leaves the plan; past this many, nothing is written so.
        for _ in steps(0..64) {
            let plan = t.inline_plan(&code.tries, &allowed, &refused);
            if plan.is_empty() {
                break;
            }
            let mut l2 = lines.clone();
            let mut j2 = jumps.clone();
            let mut t2 = thrown.clone();
            match inline_lines(&mut l2, &mut j2, &mut t2, &plan) {
                Ok(gone) => {
                    // A comparison's result tested against 0: the values compared.
                    for j in j2.values_mut() {
                        if let JumpKind::If(a, b, _) = &mut j.kind {
                            for t in [a, b] {
                                if let Some(x) = compared_test(t) {
                                    *t = x;
                                }
                            }
                        }
                    }
                    let h2 = without_vars(&head, &gone);
                    before_inline = Some((
                        std::mem::replace(&mut lines, l2),
                        std::mem::replace(&mut jumps, j2),
                        std::mem::replace(&mut head, h2),
                        std::mem::replace(thrown, t2),
                    ));
                    break;
                }
                Err(v) => {
                    refused.insert(v);
                }
            }
        }
    }
    // A name for caught exceptions that no parameter has.
    let exn = (0..)
        .map(|k| {
            if k == 0 {
                "e".to_string()
            } else {
                format!("e{k}")
            }
        })
        .find(|n| params.iter().all(|(_, p)| p != n))
        .unwrap_or_default();
    let flow = typed
        .as_ref()
        .and_then(|t| Some((t.cfg(), t.flow.as_ref()?)));
    let flow = flow.map(|(cfg, plan)| (cfg, &plan.nodes, plan));
    // The catches of each try item (a type caught again, as a catch-all's `Throwable`,
    // is caught by the first: no `catch`), each list gone over once; the item holding an
    // offset found by a search.
    let try_index = crate::dex::TryIndex::new(&code.tries);
    let mut by_list: HashMap<usize, std::rc::Rc<Vec<(String, u32)>>> = HashMap::new();
    let caught_by: Vec<std::rc::Rc<Vec<(String, u32)>>> = code
        .tries
        .iter()
        .map(|tr| {
            let key = std::sync::Arc::as_ptr(&tr.handlers) as *const u8 as usize;
            by_list
                .entry(key)
                .or_insert_with(|| {
                    let mut seen = HashSet::new();
                    std::rc::Rc::new(
                        tr.handlers
                            .iter()
                            .map(|h| {
                                let ty = h.type_.map_or("java.lang.Throwable", |i| ctx.ty(i));
                                (ty.to_string(), h.addr)
                            })
                            .filter(|(ty, _)| seen.insert(ty.clone()))
                            .collect(),
                    )
                })
                .clone()
        })
        .collect();
    // Written as blocks and loops (None where not), and whether that ran past its room.
    let render = |lines: &[Line], jumps: &HashMap<u32, Jump>, head: &str| match (flow, &failed) {
        (Some((cfg, nodes, plan)), None) if !copy_after_branch => {
            let mut r = Render {
                cfg,
                block_at: cfg
                    .blocks
                    .iter()
                    .enumerate()
                    .filter_map(|(b, blk)| {
                        Some((cfg.insns.get(blk.insns.start as usize)?.offset, b as u32))
                    })
                    .collect(),
                lines: lines.iter().map(|l| (l.offset, l)).collect(),
                jumps,
                catches: &|o| {
                    let k = try_index.find(&code.tries, o)?;
                    caught_by.get(k).map(|c| c.to_vec())
                },
                caught: &caught,
                folded: &folded,
                uncaught: &plan.uncaught,
                exn: &exn,
                out: String::new(),
                limit: room.saturating_sub(head.len()),
                open: Vec::new(),
                last_try: None,
                plain: false,
                guards: HashMap::new(),
                loops: HashMap::new(),
            };
            let done = r.nodes(nodes, 0);
            let over = r.out.len() > r.limit;
            (done.map(|()| without_last_return(r.out)), over)
        }
        _ => (None, false),
    };
    let (mut written, mut over) = render(&lines, &jumps, &head);
    if written.is_none()
        && let Some((l, j, h, t)) = before_inline.take()
    {
        (written, over) = render(&l, &j, &h);
        lines = l;
        head = h;
        *thrown = t;
    }
    // Not written as blocks for want of the class's room (not the method's own), where the
    // class is to be written again within a larger limit: the body is too large for this
    // attempt (written with `goto` here, it would be kept so where it fits). On the last
    // attempt it is written with `goto`.
    let class_room = room < ctx.method_limit;
    if written.is_none() && over && failed.is_none() && class_room && ctx.larger_limit {
        failed = Some(crate::dex::reader::ReadError {
            offset: code.insns.file_offset,
            kind: crate::DexErrorKind::BodyTooLarge,
        });
    }
    let mut body = match written {
        Some(text) => {
            stats.structured_methods += 1;
            text
        }
        None => {
            if typed.is_some() {
                stats.goto_methods += 1;
            }
            lines.iter().map(|l| l.text.as_str()).collect()
        }
    };
    // A constructor's `super(...)` or `this(...)` must come first: the declarations go
    // after it when it is the first statement.
    let is_ctor = this_reg.is_some()
        && ctx
            .dex
            .method(method)
            .ok()
            .and_then(|m| ctx.dex.string(m.name).ok())
            .is_some_and(|n| n == "<init>");
    // The text passes below, their work bounded: out of it, the body is written as
    // before them.
    let untidy = (
        body.clone(),
        head.clone(),
        thrown.clone(),
        helpers.map(|h| h.borrow().len()),
    );
    let work_before = tidy_begin(ctx.tidy_work);
    {
        // A `new` its constructor call could not be folded into: written at the call.
        if let Some(b) = late_new(&body, &|t| late_calls.get(t).cloned().flatten()) {
            body = b;
        }
        // A lock taken and released around statements: a `synchronized` block. One whose
        // rethrow is in a `try` of checked catches: with that `try` around it all.
        let checked = |t: &str| {
            if matches!(t, "java.lang.Exception" | "java.lang.Throwable") {
                return false;
            }
            let mut c = t.to_string();
            for _ in steps(0..8) {
                if let Some(k) = ctx.hierarchy.is_checked(&c) {
                    return k;
                }
                let Some(at) = c.rfind('.') else {
                    return false;
                };
                c.replace_range(at..=at, "$");
            }
            false
        };
        // A lock taken last in a `try` whose checked catches cannot take what taking it
        // throws: taken after the `try` (for a `synchronized` block below).
        for _ in steps(0..256) {
            match enter_after_try(&body, &checked) {
                Some(b) => body = b,
                None => break,
            }
        }
        let mut copies: Vec<String> = Vec::new();
        // The exception a lock's release rethrows copied first: thrown itself.
        while copies.len() < 256
            && !spent()
            && let Some((b, v)) = rethrow_copy(&body)
        {
            body = b;
            copies.push(v);
        }
        while copies.len() < 256 && !spent() {
            let folded = synchronized_block(&body)
                .or_else(|| {
                    rethrow_wrapped(&body, &checked)
                        .iter()
                        .find_map(|c| synchronized_block(c))
                })
                .or_else(|| {
                    // A `try` in one with the same catches: its statements in that one.
                    let mut c = redundant_try(&body)?;
                    for _ in steps(0..64) {
                        match redundant_try(&c) {
                            Some(d) => c = d,
                            None => break,
                        }
                    }
                    synchronized_block(&c)
                });
            let Some((b, v)) = folded else {
                break;
            };
            body = b;
            copies.push(v);
        }
        // A caught exception rethrown through a variable: rethrown itself, in its catch.
        while copies.len() < 256
            && !spent()
            && let Some((b, v)) = rethrow_in_catch(&body)
        {
            body = b;
            copies.push(v);
        }
        // A local of the class's type set to `this` alone: `this` (none in a static method).
        if let Some(own) = own {
            while copies.len() < 256
                && !spent()
                && let Some((b, v)) = this_alias(&body, &head, own)
            {
                body = b;
                // The statements calls throwing checked exceptions are known by: as written.
                let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
                for (t, _) in thrown.iter_mut() {
                    *t = outside_literals(t, &v, "this", ident);
                }
                copies.push(v);
            }
        }
        if !copies.is_empty() {
            head = without_vars(&head, &copies);
        }
        // With instructions left out, variables only they used are not declared (a type
        // they name may not be written at all).
        if edit.is_some() {
            head = head
                .lines()
                .filter(|l| {
                    // A declaration (`T r0;`) or an entry copy (`r0 = v1;`, no other effect).
                    let name = match l.split_once(" = ") {
                        Some((lhs, _)) => lhs.trim(),
                        None => l
                            .trim_end()
                            .strip_suffix(';')
                            .and_then(|d| d.rsplit(' ').next())
                            .unwrap_or(""),
                    };
                    name.is_empty() || mentions(&body, name)
                })
                .map(|l| format!("{l}\n"))
                .collect();
        }
        // Values computed for the call's arguments written in them.
        // A class by its name as written. A nested class's name is not tried with `$`: a
        // field of the outer class may have that name, and Java reads it as the field.
        let is_class = |name: &str| ctx.hierarchy.parents(name).is_some();
        // Kotlin's default arguments: chosen in the call.
        let param_names: Vec<String> = params
            .iter()
            .filter(|(r, _)| Some(*r) != this_reg)
            .map(|(_, n)| n.clone())
            .collect();
        if is_ctor && let Some((b, gone)) = default_args(&body, &param_names) {
            body = b;
            head = without_vars(&head, &gone);
        }
        if is_ctor && let Some((b, gone)) = inline_ctor_prefix(&body, &is_class) {
            body = b;
            head = without_vars(&head, &gone);
        }
        // Statements that only act before the call: run by a static method from in it.
        if is_ctor
            && let Some(helpers) = helpers
            && let Some((names, types, throws)) = declared_params(out)
        {
            // The parameters as the header declares them (one an outer instance or an enum
            // constant's name and ordinal fill is not among them), and the others.
            let hidden: Vec<String> = params
                .iter()
                .map(|(_, n)| n.clone())
                .filter(|n| !names.contains(n))
                .collect();
            let declared: Vec<(String, String)> = names.into_iter().zip(types).collect();
            let name = format!("$prologue${}", helpers.borrow().len());
            if helper_free(ctx, class_raw, helpers, &name)
                && let Some(p) = prologue_call(&body, &declared, &hidden, &name, &is_class)
                && let Some(m) =
                    prologue_method(&name, &p.texts, &declared, &p.args, p.ret, &throws)
            {
                body = p.body;
                head = without_vars(&head, &p.gone);
                helpers.borrow_mut().push(m);
            }
            // Statements computing the call's arguments: each argument's by a static method
            // in its place.
            let base = helpers.borrow().len();
            let name = |k: usize| {
                let n = format!("$prologue${}", base + k);
                helper_free(ctx, class_raw, helpers, &n).then_some(n)
            };
            // (Statements opening a labeled block taken out of it first, where that is what
            // keeps them apart from the block.)
            if let Some(p) = argument_prologues(&body, &head, &declared, &hidden, &name, &throws)
                .or_else(|| {
                    let b = label_heads_out(&body)?;
                    argument_prologues(&b, &head, &declared, &hidden, &name, &throws)
                })
            {
                body = p.body;
                head = without_vars(&head, &p.gone);
                helpers.borrow_mut().extend(p.methods);
            }
        }
        // A body that only throws, calling no constructor (a stub): Java calls the
        // superclass's constructor taking nothing first, so where it has none (none this
        // class can call), one it can is called with the exception thrown in computing its
        // first argument: still before any constructor runs.
        if is_ctor
        && let Some(helpers) = helpers
        && let Some(sup) = super_raw
        // Not an enum's (Java calls no constructor in one), nor one of a subclass of a
        // class written with its outer instance implicit (its constructors take one
        // parameter fewer than their keys, the outer instance they are called on) or of
        // a platform's nested class (it may be one). A class written inner otherwise
        // takes every parameter: its subclass's call needs an outer instance as Java's
        // implicit `super()` did.
        && [class_raw, sup].iter().all(|c| {
            ctx.hierarchy
                .access(c)
                .is_none_or(|(f, _)| f & crate::codegen::writer::flags::ENUM == 0)
        })
        && !ctx.outer_this.contains_key(sup)
        && (!sup.contains('$') || ctx.hierarchy.access(sup).is_some())
        && let Some((names, types, throws)) = declared_params(out)
        && static_throws(&throws)
        && let Some(t) = throw_only(&body, &param_names, &names, &types)
        && ctx
            .hierarchy
            .overload_keys(sup, "<init>", 0, class_raw, &|n| look(ctx, n))
            .is_some_and(|k| k.is_empty())
        {
            // The first name free (helpers of the class, its methods and its supertypes').
            let first = helpers.borrow().len();
            let name = (first..first + 256)
                .map(|k| format!("$prologue${k}"))
                .find(|n| helper_free(ctx, class_raw, helpers, n));
            let key = (1..=255).find_map(|n| {
                let keys = ctx
                    .hierarchy
                    .overload_keys(sup, "<init>", n, class_raw, &|n| look(ctx, n))?;
                match keys.as_slice() {
                    [k] => Some(k.clone()),
                    _ => None,
                }
            });
            if let Some(name) = name
                && let Some(key) = key
                && let Some(args) = throwing_args(&key, &name, &t.args.join(", "))
            {
                body = format!("{}        super({args});\n", t.kept);
                helpers.borrow_mut().push(format!(
                    "    private static <T> T {name}({}){throws} {{\n        throw {};\n    }}\n",
                    t.params.join(", "),
                    t.thrown
                ));
            }
        }
        // `Object`'s constructor does nothing: its call goes first. So does a call of one
        // that, up to `Object`'s, never lets `this` be seen, before the class's own fields
        // set: nothing can read them before; and, when each of those constructors does
        // nothing else either (pure), before other statements not naming `this`.
        if is_ctor
            && super_raw == Some("java.lang.Object")
            && !ctx.hierarchy.may_finalize(class_raw)
            && let Some(b) = object_super_first(&body)
        {
            body = b;
        } else if is_ctor
            && !ctx.hierarchy.may_finalize(class_raw)
            && let Some((key, _)) = crate::hierarchy::method_key(ctx.dex, ctx.orig_types, method)
            && ctx.hierarchy.quiet_super_call(class_raw, &key)
            && let Some(b) =
                quiet_super_first(&body, ctx.hierarchy.pure_super_call(class_raw, &key))
        {
            body = b;
        }
        // Calls on a parameter declared with wildcard type arguments: on its raw type.
        if let Some((names, types, _)) = declared_params(out)
            && let Some(b) = raw_receivers(&body, &names, &types)
        {
            body = b;
        }
        // Such a parameter stored, returned or passed: as its raw type (each call's
        // known, or no cast told by them).
        if calls_whole
            && let Some((names, types, _)) = declared_params(out)
            && let Some(b) = raw_uses(
                &body,
                &head,
                &names,
                &types,
                &calls,
                (
                    &ctx.names.display(class_raw),
                    super_raw.map(|r| ctx.names.display(r)).as_deref(),
                ),
            )
        {
            body = b;
        }
    }
    if tidy_end(work_before) {
        let (b, h, t, n) = untidy;
        (body, head) = (b, h);
        *thrown = t;
        if let (Some(helpers), Some(n)) = (helpers, n) {
            helpers.borrow_mut().truncate(n);
        }
    }
    match ctor_call_split(&body).filter(|_| is_ctor) {
        Some((call, rest)) => {
            out.push_str(&call);
            out.push_str(&head);
            out.push_str(&rest);
        }
        None => {
            out.push_str(&head);
            out.push_str(&body);
        }
    }
    // Ranges that do not start or end on a written instruction: listed as in fallback mode.
    'tries: for (ti, tr) in code.tries.iter().enumerate() {
        if opened[ti] && closed[ti] {
            continue;
        }
        let end = tr.start.saturating_add(u32::from(tr.count));
        for h in tr.handlers.iter() {
            // Past the limit the class fails; stop writing.
            if out.len() > ctx.limit {
                break 'tries;
            }
            let ty = h.type_.map(|i| ctx.ty(i)).unwrap_or("*");
            let _ = writeln!(
                out,
                "        {}",
                Note::CatchRange {
                    ty: &super::comment_text(ty),
                    start: &tr.start,
                    end: &end,
                    handler: &label(h.addr),
                }
            );
        }
    }
    (count, failed)
}

pub(super) fn field_name(ctx: &Ctx, idx: u32) -> String {
    match ctx.dex.field(idx) {
        Ok(f) => {
            let name = ctx.dex.string(f.name).unwrap_or_default();
            // The name it is renamed to, looked up within the lookup work; past it, the
            // dex's, with a note (it may be another field's).
            match ctx.members.field_within(
                ctx.raw_ty(f.class),
                &name,
                ctx.raw_ty(f.type_),
                &work(ctx),
            ) {
                Some(n) => crate::rename::code_ident(n).into_owned(),
                None => format!("{} {}", crate::rename::code_ident(&name), Note::NotLookedUp),
            }
        }
        Err(_) => format!("field@{idx}"),
    }
}

/// Name field `idx` is written by where its class declares it (looked for there only).
pub(super) fn own_field_name(ctx: &Ctx, idx: u32) -> String {
    match ctx.dex.field(idx) {
        Ok(f) => {
            let name = ctx.dex.string(f.name).unwrap_or_default();
            crate::rename::code_ident(ctx.members.field(
                ctx.raw_ty(f.class),
                &name,
                ctx.raw_ty(f.type_),
            ))
            .into_owned()
        }
        Err(_) => format!("field@{idx}"),
    }
}

/// Name method `idx` is written by where its class declares it (looked for there only).
pub(super) fn own_method_name(ctx: &Ctx, idx: u32) -> String {
    match ctx.dex.method(idx) {
        Ok(m) => {
            let name = ctx.dex.string(m.name).unwrap_or_default();
            let desc =
                crate::members::method_descriptor(ctx.dex, ctx.orig_types, idx).unwrap_or_default();
            crate::rename::code_ident(ctx.members.method(ctx.raw_ty(m.class), &name, &desc))
                .into_owned()
        }
        Err(_) => format!("method@{idx}"),
    }
}

fn static_field(ctx: &Ctx, idx: u32) -> String {
    match ctx.dex.field(idx) {
        Ok(f) => format!("{}.{}", ctx.ty(f.class), field_name(ctx, idx)),
        Err(_) => format!("field@{idx}"),
    }
}

/// Whether type `t` is int or narrower.
fn integral_ty(t: &Option<String>) -> bool {
    matches!(t.as_deref(), Some("int" | "short" | "byte" | "char"))
}

/// The expression `x op y` (operands declared `xt` and `yt`) whose result is declared
/// `res`. A boolean result of `&`, `|` or `^` with an integral operand: an integral
/// value reaches a boolean (returned, stored) as itself, any value, so `|` is written
/// with each integral operand `x != 0` (true when either is not 0, as the value), and
/// `&` and `^` on the values, `(x & y) != 0`, a boolean operand as 1 or 0. (A boolean
/// field or array element keeps the low 8 bits stored: a value of 256 or more stored
/// whole is read otherwise there.) Others: [`bool_operand`] for each. With the text,
/// for the boolean ones, the operands as they are: what the caller writes unless each
/// integral operand holds 0 or 1 only (`Typed::zero_one`: the result is 0 or 1 then,
/// as written, wherever it is read, given that a boolean operand holds 0 or 1 too, as
/// Java's does: one read from a method returning a boolean or a boolean field may hold
/// another int in the code, and is read as Java's boolean wherever this output reads
/// it) or the result is read only as a boolean (`Typed::boolean_only`): otherwise its
/// value may be read as the number it is, more than 0 or 1, and Java has no type for it
/// (a compiler sees the error).
fn bool_expr(
    x: String,
    xt: Option<String>,
    y: String,
    yt: Option<String>,
    res: &Option<String>,
    op: &str,
) -> (String, Option<String>) {
    let integral =
        |t: &Option<String>| matches!(t.as_deref(), Some("int" | "short" | "byte" | "char"));
    let mixed = res.as_deref() == Some("boolean")
        && matches!(op, "&" | "|" | "^")
        && (integral(&xt) || integral(&yt));
    if !mixed {
        let x = bool_operand(x, xt, res, op);
        let y = bool_operand(y, yt, res, op);
        return (format!("{x} {op} {y}"), None);
    }
    let plain = Some(format!("{x} {op} {y}"));
    let boolean = |t: &Option<String>| t.as_deref() == Some("boolean");
    if op == "|" {
        let each = |v: String, t: &Option<String>| match v.as_str() {
            "0" => "false".to_string(),
            "1" => "true".to_string(),
            _ if boolean(t) => v,
            _ => format!("({v} != 0)"),
        };
        return (format!("{} | {}", each(x, &xt), each(y, &yt)), plain);
    }
    let value = |v: String, t: &Option<String>| match v.as_str() {
        "true" => "1".to_string(),
        "false" => "0".to_string(),
        _ if boolean(t) => format!("({v} ? 1 : 0)"),
        _ => v,
    };
    (
        format!("({} {op} {}) != 0", value(x, &xt), value(y, &yt)),
        plain,
    )
}

/// Operand `text` (declared `have`) of operator `op` whose result is declared `res`,
/// where boolean and int meet: in a boolean `&`, `|` or `^` a literal 0 or 1 is
/// `false` or `true`; in an int result a boolean is 1 or 0 (a literal one written so).
/// Otherwise unchanged.
fn bool_operand(text: String, have: Option<String>, res: &Option<String>, op: &str) -> String {
    let logical = matches!(op, "&" | "|" | "^");
    match (res.as_deref(), have.as_deref()) {
        (Some("boolean"), _) if logical && text == "0" => "false".to_string(),
        (Some("boolean"), _) if logical && text == "1" => "true".to_string(),
        (Some("int" | "long" | "short" | "byte" | "char"), Some("boolean")) => {
            match text.as_str() {
                "1" | "true" => "1".to_string(),
                "0" | "false" => "0".to_string(),
                _ => format!("({text} ? 1 : 0)"),
            }
        }
        _ => text,
    }
}

/// Whether integer literal `text` (decimal or `0x` hex, maybe negative, maybe with a
/// comment after it) is in the range of `want` (byte, short or char); false when it
/// cannot be read.
fn literal_fits(text: &str, want: &str) -> bool {
    let num = text.split(' ').next().unwrap_or_default();
    let (neg, mag) = match num.strip_prefix('-') {
        Some(m) => (true, m),
        None => (false, num),
    };
    let mag = match mag.strip_prefix("0x") {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => mag.parse::<i64>().ok(),
    };
    let Some(m) = mag else {
        return false;
    };
    let v = if neg { -m } else { m };
    let (lo, hi) = match want {
        "byte" => (-128, 127),
        "short" => (-32768, 32767),
        "char" => (0, 65535),
        _ => return false,
    };
    (lo..=hi).contains(&v)
}

/// Raw type names of the parameters of method `idx` (empty when not readable).
fn param_types<'a>(ctx: &Ctx<'a>, idx: u32, most: usize) -> Vec<&'a str> {
    ctx.dex
        .method(idx)
        .and_then(|m| ctx.dex.proto(m.proto))
        .and_then(|p| ctx.dex.type_list_head(p.parameters_off, most))
        .map(|l| {
            l.iter()
                .map(|t| ctx.orig_types.get(*t as usize).map_or("?", |s| &**s))
                .collect()
        })
        .unwrap_or_default()
}

/// Raw type name of field `idx` (empty when not readable).
fn field_raw(ctx: &Ctx, idx: u32) -> String {
    ctx.dex
        .field(idx)
        .map(|f| ctx.raw_ty(f.type_).to_string())
        .unwrap_or_default()
}

/// Name, (raw, shown) owner, and for each of its first `most` parameters whether it
/// takes two registers.
pub(super) fn method_parts(
    ctx: &Ctx,
    idx: u32,
    most: usize,
) -> (String, (String, String), Vec<bool>) {
    let Ok(m) = ctx.dex.method(idx) else {
        return (
            format!("method@{idx}"),
            (String::new(), String::new()),
            Vec::new(),
        );
    };
    let name = ctx.dex.string(m.name).unwrap_or_default();
    // The name it is renamed to, looked up within the lookup work; past it, the dex's,
    // with a note (it may be another method's).
    let renamed = crate::members::renamed_method(
        ctx.members,
        ctx.dex,
        ctx.orig_types,
        idx,
        ctx.raw_ty(m.class),
        &name,
        ctx.lookups,
    );
    let name = match renamed {
        Some(n) => crate::rename::code_ident(n).into_owned(),
        None => format!("{} {}", crate::rename::code_ident(&name), Note::NotLookedUp),
    };
    let params = ctx
        .dex
        .proto(m.proto)
        .and_then(|p| ctx.dex.type_list_head(p.parameters_off, most))
        .map(|l| {
            l.iter()
                .map(|t| matches!(ctx.raw_ty(*t), "long" | "double"))
                .collect()
        })
        .unwrap_or_default();
    (
        name,
        (ctx.raw_ty(m.class).to_string(), ctx.ty(m.class).to_string()),
        params,
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::compound_assigns;
    use super::{
        Called, Prologue, VarSlots, argument_prologues, bool_expr, bool_int, bool_operand,
        calls_unqualified, cast_returns, cast_uses, catchable, checked_calls, ctor_call_split,
        declared_params, default_args, ends_abruptly, enter_after_try, inert_before,
        inline_ctor_prefix, interface_init, label_heads_out, late_new, literal_fits, named_params,
        names_word, object_super_first, outside_literals, prologue_call, prologue_method,
        quiet_super_first, raw_receivers, raw_type, raw_uses, record_once, redundant_try,
        rethrow_copy, rethrow_in_catch, rethrow_wrapped, rewhile, sneaky_method, sneaky_throws,
        split_args, synchronized_block, this_alias, without_last_return, without_literals,
        without_vars,
    };
    use super::{
        Jump, JumpKind, Line, PlainFields, bare_line, bare_values, inline_lines, place, primary,
    };
    use super::{
        balanced, bare_between, bool_test, call, compared_test, debug_locals, declare_at_assign,
        declares, fold_booleans, identifiers, implicit_receivers, inline_single_use, known_type,
        label_line, literal, logical_test, logical_tests, method_head_through, name_catches,
        name_for_call, name_for_new, name_for_type, negated, param_name, rename_vars,
        renamed_keeping, return_type, unique_name, unlabel_jumps, valid_name,
    };
    use super::{cut_at, flattened_loops, last_loop_in, rewrite_at};
    use std::collections::HashSet;

    #[test]
    fn widening() {
        for (from, to) in [
            ("int", "int"),
            ("byte", "short"),
            ("byte", "double"),
            ("char", "int"),
            ("char", "long"),
            ("int", "long"),
            ("long", "float"),
            ("float", "double"),
        ] {
            assert!(super::widens(from, to), "{from} -> {to}");
        }
        for (from, to) in [
            ("int", "short"),
            ("byte", "char"),
            ("short", "char"),
            ("char", "short"),
            ("double", "float"),
            ("boolean", "int"),
            ("int", "boolean"),
            ("int", "java.lang.Integer"),
        ] {
            assert!(!super::widens(from, to), "{from} -> {to}");
        }
    }

    #[test]
    fn literals_in_range_are_seen() {
        assert!(literal_fits("127", "byte"));
        assert!(literal_fits("-128", "byte"));
        assert!(!literal_fits("128", "byte"));
        assert!(!literal_fits("200 /* 0xc8 */", "byte"));
        assert!(literal_fits("0x7fff", "short"));
        assert!(!literal_fits("-1", "char"));
        assert!(literal_fits("65535", "char"));
        assert!(!literal_fits("1.0f", "char"));
    }

    #[test]
    fn a_first_constructor_call_is_found() {
        let split = |t: &str| ctor_call_split(t);
        let pair = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        assert_eq!(
            split("        // line 3\n\n        super(v1);\n        x();\n"),
            pair(
                "        // line 3\n\n        super(v1);\n",
                "        x();\n"
            )
        );
        assert_eq!(split("        this(0);\n"), pair("        this(0);\n", ""));
        // Comments: block ones of their own line, one after the call.
        assert_eq!(
            split("        /* a */\n        super(); /* b */\n        x();\n"),
            pair(
                "        /* a */\n        super(); /* b */\n",
                "        x();\n"
            )
        );
        assert_eq!(split("        /* a */ x();\n        super();\n"), None);
        // Taken out of labeled blocks it opens.
        assert_eq!(
            split(
                "        // a\n        L0001: {\n            L0a: {\n                // b\n                super();\n                x();\n            }\n        }\n"
            ),
            pair(
                "        // a\n        super();\n",
                "        L0001: {\n            L0a: {\n                // b\n                x();\n            }\n        }\n"
            )
        );
        // Not first, not right in the body or its labeled blocks, not a call to one,
        // or not on one line.
        assert_eq!(split("        x();\n        super();\n"), None);
        assert_eq!(split("        L0001: {\n        super();\n"), None);
        assert_eq!(
            split("        C0001: while (true) {\n            super();\n"),
            None
        );
        assert_eq!(split("        try {\n            super();\n"), None);
        assert_eq!(split("        Lxyz: {\n            super();\n"), None);
        assert_eq!(split("        L: {\n            super();\n"), None);
        assert_eq!(split("        super.f();\n"), None);
        assert_eq!(split("        superb();\n"), None);
        assert_eq!(split("        super(a,\n            b);\n"), None);
    }

    #[test]
    fn inline_ctor_prefix_deep() {
        // Values each read by the next: a few written in each other, too many to look
        // through left as they are (not one frame each).
        let chain = |n: usize| {
            let mut s = String::from("        r0 = v1.a();\n");
            for k in 1..=n {
                s.push_str(&format!("        r{k} = v1.b(r{});\n", k - 1));
            }
            s.push_str(&format!("        super(r{n});\n"));
            s
        };
        assert_eq!(
            inline_ctor_prefix(&chain(2), &|_| false).map(|(b, _)| b),
            Some("        super(v1.b(v1.b(v1.a())));\n".to_string())
        );
        assert_eq!(inline_ctor_prefix(&chain(100), &|_| false), None);
        assert_eq!(inline_ctor_prefix(&chain(100_000), &|_| false), None);
    }

    #[test]
    fn inline_ctor_prefix_cases() {
        // A copy of `this` read nowhere: left out; read after the call, or a value not a name: not.
        assert_eq!(
            inline_ctor_prefix(
                "        r0 = this;\n        this(1);\n        r0.a();\n",
                &|_| false
            ),
            None
        );
        assert_eq!(
            inline_ctor_prefix("        r0 = a();\n        this(1);\n", &|_| false),
            None
        );
        assert_eq!(
            inline_ctor_prefix(
                "        r0 = this;\n        r1 = v7;\n        this(r1, null);\n",
                &|_| false
            ),
            Some((
                "        this(v7, null);\n".to_string(),
                vec!["r1".to_string(), "r0".to_string()]
            ))
        );
        let f = |s: &str| {
            inline_ctor_prefix(s, &|n| n.starts_with("t.")).map(|(b, g)| (b, g.join(",")))
        };
        // A value read by the call.
        assert_eq!(
            f("        // line 3\n        r1 = v1.size();\n        super(r1);\n        x();\n"),
            Some((
                "        // line 3\n        super(v1.size());\n        x();\n".into(),
                "r1".into()
            ))
        );
        // A chain, kept in order; an operand with spaces is put in brackets.
        assert_eq!(
            f(
                "        r1 = a();\n        r2 = r1 + 1;\n        r3 = b(r2);\n        this(r3, r2_1);\n"
            ),
            Some((
                "        this(b(a() + 1), r2_1);\n".into(),
                "r1,r2,r3".into()
            ))
        );
        assert_eq!(
            f("        r1 = a();\n        r2 = r1 + 1;\n        r3 = r2.b();\n        this(r3);\n"),
            Some(("        this((a() + 1).b());\n".into(), "r1,r2,r3".into()))
        );
        // Two values computed in the order the call reads them; or not.
        assert_eq!(
            f("        r1 = a();\n        r2 = b();\n        super(r1, r2);\n"),
            Some(("        super(a(), b());\n".into(), "r1,r2".into()))
        );
        assert_eq!(
            f("        r1 = a();\n        r2 = b();\n        super(r2, r1);\n"),
            None
        );
        // A literal may move.
        assert_eq!(
            f("        r1 = 4;\n        r2 = b();\n        super(r2, r1);\n"),
            Some(("        super(b(), 4);\n".into(), "r1,r2".into()))
        );
        // Read again past the call, read twice, another statement, a condition.
        assert_eq!(
            f("        r1 = a();\n        super(r1);\n        r1.x();\n"),
            None
        );
        assert_eq!(f("        r1 = a();\n        super(r1, r1);\n"), None);
        assert_eq!(f("        this.x = v1;\n        super();\n"), None);
        assert_eq!(f("        r1 = c ? a() : b();\n        super(r1);\n"), None);
        // Not a variable of the typed pass; a name in a string.
        assert_eq!(f("        x = a();\n        super(x);\n"), None);
        assert_eq!(
            f("        r1 = a();\n        super(\"r1\", r1);\n"),
            Some(("        super(\"r1\", a());\n".into(), "r1".into()))
        );
        // An outer instance's `super`.
        assert_eq!(
            f("        r2 = v1.get();\n        r2.super();\n"),
            Some(("        v1.get().super();\n".into(), "r2".into()))
        );
        // A literal read twice; a member of the same name is not the variable.
        assert_eq!(f("        r1 = 4;\n        super(r1, r1);\n"), None);
        assert_eq!(
            f("        r1 = a();\n        super(v1.r1(r1));\n"),
            Some(("        super(v1.r1(a()));\n".into(), "r1".into()))
        );
        assert_eq!(ctor_call_split(""), None);
        // A name read before it is set again; set twice.
        assert_eq!(
            f("        r1 = r2;\n        r2 = b();\n        super(r1, r2);\n"),
            None
        );
        assert_eq!(
            f("        r1 = a();\n        r1 = b();\n        super(r1);\n"),
            None
        );
        // Computed before the value in its reader: a call made, a field read, a cast;
        // not a call opened on a local.
        assert_eq!(f("        r1 = a();\n        super(b(), r1);\n"), None);
        assert_eq!(f("        r1 = a();\n        super(Foo.s.m(r1));\n"), None);
        assert_eq!(
            f("        r1 = a();\n        super((java.lang.String) v1, r1);\n"),
            None
        );
        assert_eq!(
            f("        r1 = a();\n        super(new Foo(r1));\n"),
            Some(("        super(new Foo(a()));\n".into(), "r1".into()))
        );
        // An array of a literal size may go into a constructor call.
        assert_eq!(
            f("        r1 = new t.A[0];\n        r2 = new t.B(r1);\n        this(r2);\n"),
            Some((
                "        this(new t.B(new t.A[0]));\n".into(),
                "r1,r2".into()
            ))
        );
        assert_eq!(
            f("        r1 = a();\n        super(v2.m(v3, \"s\", r1));\n"),
            Some(("        super(v2.m(v3, \"s\", a()));\n".into(), "r1".into()))
        );
        // A literal before is nothing computed; a literal value may go after a call.
        assert_eq!(
            f("        r1 = 5;\n        super(b(), r1);\n"),
            Some(("        super(b(), 5);\n".into(), "r1".into()))
        );
        // A unary value in an operand: bracketed.
        assert_eq!(
            f("        r1 = -5;\n        r2 = -r1;\n        super(r2);\n"),
            Some(("        super(-(-5));\n".into(), "r1,r2".into()))
        );
        // A lambda.
        assert_eq!(
            f("        r1 = a();\n        r2 = () -> r1.x();\n        super(r2);\n"),
            None
        );
        // A read in a comment after a quote there counts too (it opens nothing).
        assert_eq!(
            f("        r1 = a();\n        super(r1);\n        x(); // it's r1\n"),
            None
        );
        // An array of a literal size may move after a call.
        assert_eq!(
            f("        r1 = new t.A[0];\n        r2 = b();\n        super(r2, r1);\n"),
            Some(("        super(b(), new t.A[0]);\n".into(), "r1,r2".into()))
        );
        // A quote in a comment past the call opens nothing: the read there is seen.
        assert_eq!(
            f("        r1 = a();\n        super(r1);\n        // it's\n        r1.x();\n"),
            None
        );
    }

    #[test]
    fn inert_starts() {
        let inert = |p: &str| inert_before(p, &|n| n == "t.C");
        // A static method of a class; of a field of one, not; a constructor call.
        assert!(inert("super(t.C.m("));
        // A cast to a primitive or a class; a field in brackets is no cast.
        assert!(inert("super((int) ("));
        assert!(inert("super((t.C[]) ("));
        assert!(!inert("super((t.Foo.f) * "));
        // A shift assignment is no comparison.
        assert!(!inert("super(v1 >>= "));
        assert!(inert("super(v1 >= "));
        assert!(inert("this(288 /* 0x120 */, "));
        assert!(!inert("this(288 /* 0x120 "));
        assert!(!inert("super(t.C.f.m("));
        assert!(inert("super(new t.D(v1, "));
        assert!(!inert("super(new t.D[2], "));
        assert!(inert("super(v1, "));
        assert!(inert("v2.super("));
        assert!(!inert("super(this.x, "));
        assert!(inert("super(v1 + "));
        assert!(!inert("super(\"a\\\"\", "));
        // A cast or an operator applies after; a call made, a condition, an element: not.
        assert!(inert("this((t.C) "));
        // `null` cast throws nothing; a cast value, or a name starting `null`, may.
        assert!(inert("this((t.C) null, (t.C[]) null, "));
        assert!(!inert("this((t.C) v1, "));
        assert!(!inert("this((t.C) nullable, "));
        assert!(inert("super(-"));
        assert!(inert("super((v1 + 2) * "));
        assert!(!inert("super(f(v1) + "));
        assert!(!inert("super(v1 ? 1 : "));
        assert!(!inert("super(c && "));
        assert!(!inert("super(v1[0], "));
        assert!(!inert("super((v1.f) "));
        // What may throw is applied once its operand ends: before the value, not.
        assert!(!inert("super((java.lang.String) v1, "));
        assert!(!inert("super(v1 / v2 + "));
        assert!(inert("super(v1 / ("));
        assert!(inert("super(1.5f * "));
    }

    #[test]
    fn vars_left_out_of_a_head() {
        let head = "        int r1;\n        r1 = v1;\n        int r2;\n";
        assert_eq!(without_vars(head, &["r1".to_string()]), "        int r2;\n");
    }

    #[test]
    fn object_constructor_first() {
        let f = object_super_first;
        assert_eq!(
            f("        this.this$0 = v1;\n        // line 3\n        super();\n        x();\n")
                .as_deref(),
            Some("        super();\n        this.this$0 = v1;\n        // line 3\n        x();\n")
        );
        // Already first; nested; twice.
        assert_eq!(f("        // a\n        super();\n"), None);
        assert_eq!(
            f("        if (c) {\n            super();\n        }\n"),
            None
        );
        assert_eq!(
            f("        x();\n        super();\n        super();\n"),
            None
        );
    }

    #[test]
    fn argument_statements() {
        let head = "        /* registers: 9 */\n        java.lang.String r0;\n        java.lang.StringBuilder r1;\n        java.lang.String r2;\n        a.B r3;\n        int r4;\n        int r5;\n        T r6;\n";
        let params: Vec<(String, String)> = [
            ("v1", "java.lang.String"),
            ("v2", "int"),
            ("v3", "a.B"),
            ("v4", "int"),
        ]
        .iter()
        .map(|(n, t)| (n.to_string(), t.to_string()))
        .collect();
        let f = |body: &str| {
            argument_prologues(body, head, &params, &[], &|k| Some(format!("$p${k}")), "")
        };
        // A check, then the value built: one method in its argument's place.
        let body = "        r0 = \"s\";\n        a.C.check(v1, r0);\n        r1 = new java.lang.StringBuilder(v1);\n        // line 3\n        r2 = r1.toString();\n        // line 4\n        super(r2, v2, 1 + 2, null);\n        this.x = v2;\n";
        let p = f(body).unwrap();
        assert_eq!(
            p.body,
            "        // line 4\n        super($p$0(v1), v2, 1 + 2, null);\n        this.x = v2;\n"
        );
        assert_eq!(
            p.methods,
            vec![
                "    private static java.lang.String $p$0(java.lang.String v1) {\n        java.lang.String r0;\n        java.lang.StringBuilder r1;\n        java.lang.String r2;\n        r0 = \"s\";\n        a.C.check(v1, r0);\n        r1 = new java.lang.StringBuilder(v1);\n        // line 3\n        r2 = r1.toString();\n        return r2;\n    }\n"
                    .to_string()
            ]
        );
        assert_eq!(p.gone, vec!["r0", "r1", "r2"]);
        // `null` cast to pick an overload computes nothing; a cast member read does.
        let cast = body.replace("1 + 2, null);", "1 + 2, (a.D[]) null);");
        assert_eq!(
            f(&cast).unwrap().body,
            "        // line 4
        super($p$0(v1), v2, 1 + 2, (a.D[]) null);
        this.x = v2;
"
        );
        assert_eq!(
            f(&body.replace("1 + 2, null);", "1 + 2, (a.D) a.E.f);")),
            None
        );
        // Two arguments computed in their order, a block among them; a copy of `this` read
        // nowhere left out, a copy of a parameter written in the call.
        let body = "        r3 = this;\n        r4 = v2 & 1;\n        L1: {\n            if (r4 == 0) {\n                r5 = v4;\n                break L1;\n            }\n            r5 = 0;\n        }\n        r0 = v1;\n        r2 = a.C.f(v1);\n        this(r5, (v2 & 2) != 0 ? null : r0, r2);\n";
        let p = f(body).unwrap();
        assert_eq!(
            p.body,
            "        this($p$0(v2, v4), (v2 & 2) != 0 ? null : v1, $p$1(v1));\n"
        );
        assert_eq!(p.methods.len(), 2);
        assert!(p.methods.first().unwrap().contains("int $p$0(int v2, int v4) {\n        int r4;\n        int r5;\n        r4 = v2 & 1;\n        L1: {\n"));
        assert_eq!(p.gone, vec!["r3", "r0", "r4", "r5", "r2"]);
        // A parameter a part sets, returned.
        assert_eq!(
            f("        if (v2 == 0) {\n            v3 = a.C.g();\n        }\n        super(v3);\n")
                .map(|p| p.body),
            Some("        super($p$0(v2, v3));\n".to_string())
        );
        for body in [
            // The parts against their arguments' order.
            "        r2 = a.C.f(v1);\n        r0 = a.C.f(v1);\n        super(r0, r2);\n",
            // Another argument computing (a field read, a call, a division).
            "        r0 = a.C.f(v1);\n        super(r0, v3.x);\n",
            "        r0 = a.C.f(v1);\n        super(a.C.f(v1), r0);\n",
            "        r0 = a.C.f(v1);\n        super(r0, v2 / v4);\n",
            "        r0 = a.C.f(v1);\n        super(r0, v2 = 1);\n",
            "        r0 = a.C.f(v1);\n        super(r0, v2 <<= 1);\n",
            // A name not a parameter (a field) in another.
            "        r0 = a.C.f(v1);\n        super(r0, seen);\n",
            // Read after the call, or by two arguments.
            "        r0 = a.C.f(v1);\n        super(r0);\n        this.s = r0;\n",
            "        r0 = a.C.f(v1);\n        super(r0, r0);\n",
            // A parameter a part sets read by another argument or after the call.
            "        v2 = a.C.h();\n        r0 = a.C.f(v1);\n        super(r0, v2);\n",
            "        v4 = a.C.h();\n        r0 = a.C.f(v1);\n        super(r0);\n        this.x = v4;\n",
            // `this`, a jump out, a type variable, an argument not a variable.
            "        r0 = a.C.f(this);\n        super(r0);\n",
            "        r0 = a.C.f(v1);\n        return;\n        super(r0);\n",
            "        r6 = a.C.t(v1);\n        super(r6);\n",
            "        r0 = a.C.f(v1);\n        super((java.lang.Object) r0);\n",
            // A statement not right in the body, nothing before the call.
            "            r0 = a.C.f(v1);\n        super(r0);\n",
            "        super(v1);\n",
        ] {
            assert_eq!(f(body), None, "{body}");
        }
        // A copy of a parameter set after it: kept, the part returning the copy.
        let p = f("        r0 = v1;\n        v1 = a.C.h();\n        super(r0);\n").unwrap();
        assert_eq!(p.body, "        super($p$0(v1));\n");
        assert!(
            p.methods
                .first()
                .unwrap()
                .ends_with("        return r0;\n    }\n")
        );
        let body = "        r0 = a.C.f(v1);\n        super(r0);\n";
        // A parameter the header does not show, a name taken, a `throws` naming a type
        // variable.
        let hidden = ["v1".to_string()];
        assert_eq!(
            argument_prologues(
                body,
                head,
                &params,
                &hidden,
                &|k| Some(format!("$p${k}")),
                ""
            ),
            None
        );
        assert_eq!(
            argument_prologues(body, head, &params, &[], &|_| None, ""),
            None
        );
        assert_eq!(
            argument_prologues(
                body,
                head,
                &params,
                &[],
                &|k| Some(format!("$p${k}")),
                " throws E"
            ),
            None
        );
        assert!(
            argument_prologues(
                body,
                head,
                &params,
                &[],
                &|k| Some(format!("$p${k}")),
                " throws a.E"
            )
            .unwrap()
            .methods
            .first()
            .unwrap()
            .contains("(java.lang.String v1) throws a.E {")
        );
    }

    #[test]
    fn label_heads_taken_out() {
        let body = "        L0019: {\n            r0 = \"p\";\n            // line 41\n            r1 = v3.readInt();\n            // line 42\n            if (r2 != 0) {\n                break L0019;\n            }\n            r2 = null;\n        }\n        this(r1, r2);\n";
        assert_eq!(
            label_heads_out(body).as_deref(),
            Some(
                "        r0 = \"p\";\n        // line 41\n        r1 = v3.readInt();\n        L0019: {\n            // line 42\n            if (r2 != 0) {\n                break L0019;\n            }\n            r2 = null;\n        }\n        this(r1, r2);\n"
            )
        );
        // A jump, a block or a nested label first: nothing taken out.
        for first in ["return;", "break L0019;", "if (r2 != 0) {", "L0020: {"] {
            let b = body.replace(
                "            r0 = \"p\";\n            // line 41\n            r1 = v3.readInt();\n",
                &format!("            {first}\n"),
            );
            assert_eq!(label_heads_out(&b), None, "{first}");
        }
        // Not right in the body.
        assert_eq!(
            label_heads_out(&body.replace("        L0019: {", "         L0019: {")),
            None
        );
        // A jump by goto stops it; a statement starting with `L` does not.
        let goto = body.replace("            r0 = \"p\";", "            goto L0030;");
        assert_eq!(label_heads_out(&goto), None);
        let log = body.replace("            r0 = \"p\";", "            Log.d(r0);");
        assert!(label_heads_out(&log).is_some_and(|b| b.starts_with("        Log.d(r0);\n")));
        // Blocks after the call stay as they are.
        let after = format!(
            "        this(r1, r2);\n{}",
            body.replace("        this(r1, r2);\n", "")
        );
        assert_eq!(label_heads_out(&after), None);
        let after_super = after.replace("this(", "super(");
        assert_eq!(label_heads_out(&after_super), None);
        // The call at the start of a block: taken out with the others.
        let inside = "        L0019: {\n            r0 = v1;\n            super(r0);\n            if (v2 == 0) {\n                break L0019;\n            }\n        }\n";
        assert_eq!(
            label_heads_out(inside).as_deref(),
            Some(
                "        r0 = v1;\n        super(r0);\n        L0019: {\n            if (v2 == 0) {\n                break L0019;\n            }\n        }\n"
            )
        );
        // A block after it: as it is.
        let later = format!("{inside}        L0020: {{\n            r1 = v1;\n        }}\n");
        assert_eq!(
            label_heads_out(&later).as_deref(),
            Some(
                "        r0 = v1;\n        super(r0);\n        L0019: {\n            if (v2 == 0) {\n                break L0019;\n            }\n        }\n        L0020: {\n            r1 = v1;\n        }\n"
            )
        );
    }

    #[test]
    fn object_super_first_in_labels() {
        let body = "        L0010: {\n            r0 = \"path\";\n            kotlin.jvm.internal.Intrinsics.checkNotNullParameter(v1, r0);\n            super();\n            if (v2 == 0) {\n                break L0010;\n            }\n        }\n        return;\n";
        assert_eq!(
            object_super_first(body).as_deref(),
            Some(
                "        super();\n        L0010: {\n            r0 = \"path\";\n            kotlin.jvm.internal.Intrinsics.checkNotNullParameter(v1, r0);\n            if (v2 == 0) {\n                break L0010;\n            }\n        }\n        return;\n"
            )
        );
        // In another block: not every way runs it.
        let branch = body.replace("        L0010: {", "        if (v2 != 0) {");
        assert_eq!(object_super_first(&branch), None);
        // A label not right above it.
        let deeper = body.replace("            super();", "                super();");
        assert_eq!(object_super_first(&deeper), None);
    }

    #[test]
    fn prologue_statements() {
        let params = vec![
            ("v2".to_string(), "java.lang.String".to_string()),
            ("v3".to_string(), "int".to_string()),
        ];
        let src = "        r0 = \"source\";\n        kotlin.jvm.internal.Intrinsics.checkNotNullParameter(v2, r0);\n        // line 53\n        super(v3, v2);\n        return;\n";
        let Prologue {
            body,
            gone,
            texts,
            args,
            ret,
        } = prologue_call(src, &params, &[], "$prologue$0", &|n| {
            n.starts_with("kotlin.")
        })
        .unwrap();
        assert_eq!(
            body,
            "        // line 53\n        super($prologue$0(v2, v3), v2);\n        return;\n"
        );
        assert_eq!(gone, vec!["r0".to_string()]);
        assert_eq!(
            texts,
            vec![
                "kotlin.jvm.internal.Intrinsics.checkNotNullParameter(v2, \"source\");".to_string()
            ]
        );
        assert_eq!((args.clone(), ret), (vec![0, 1], 1));
        assert_eq!(
            prologue_method(
                "$prologue$0",
                &texts,
                &params,
                &args,
                ret,
                " throws java.io.IOException"
            )
            .as_deref(),
            Some(
                "    private static int $prologue$0(java.lang.String v2, int v3) throws java.io.IOException {\n        kotlin.jvm.internal.Intrinsics.checkNotNullParameter(v2, \"source\");\n        return v3;\n    }\n"
            )
        );
        // Values set after them, written into the call.
        let more = src.replace(
            "        // line 53\n        super(v3, v2);",
            "        r1 = v2.trim();\n        super(v3, r1);",
        );
        assert_eq!(
            prologue_call(&more, &params, &[], "p", &|_| false).map(|r| r.body),
            Some("        super(p(v2, v3), v2.trim());\n        return;\n".to_string())
        );
        // A literal left for the call: set in it too.
        assert_eq!(
            prologue_call(
                &src.replace("        // line 53\n", "        r1 = 0;\n")
                    .replace("super(v3, v2);", "super(v3, r1);"),
                &params,
                &[],
                "p",
                &|_| false
            )
            .map(|r| r.body),
            Some("        super(p(v2, v3), 0);\n        return;\n".to_string())
        );
        // A cast before the parameter: still.
        assert_eq!(
            prologue_call(
                &src.replace("super(v3, v2);", "super((t.C) v2, v3);"),
                &params,
                &[],
                "p",
                &|n| n == "t.C"
            )
            .map(|r| r.body),
            Some(
                "        // line 53\n        super((t.C) p(v2), v3);\n        return;\n"
                    .to_string()
            )
        );
        // An open static call before the parameter: still.
        assert_eq!(
            prologue_call(
                &src.replace("super(v3, v2);", "super(t.C.m(v2), v3);"),
                &params,
                &[],
                "p",
                &|n| n == "t.C"
            )
            .map(|r| r.body),
            Some(
                "        // line 53\n        super(t.C.m(p(v2)), v3);\n        return;\n"
                    .to_string()
            )
        );
        assert!(
            prologue_call(
                &src.replace("super(v3, v2);", "super(new t.C(v2), v3);"),
                &params,
                &[],
                "p",
                &|n| n == "t.C"
            )
            .is_some()
        );
        assert!(
            prologue_call(
                &src.replace("super(v3, v2);", "super(\"a, b\", v2);"),
                &params,
                &[],
                "p",
                &|_| false
            )
            .is_some()
        );
        assert_eq!(
            prologue_call(
                &src.replace("super(v3, v2);", "super(\"a\" + COUNT, v2);"),
                &params,
                &[],
                "p",
                &|_| false
            ),
            None
        );
        // A field read before the parameter; a lambda in the call.
        assert_eq!(
            prologue_call(
                &src.replace("super(v3, v2);", "super(COUNT, v3);"),
                &params,
                &[],
                "p",
                &|_| false
            ),
            None
        );
        assert_eq!(
            prologue_call(
                &src.replace("super(v3, v2);", "super(v3, () -> v2);"),
                &params,
                &[],
                "p",
                &|_| false
            ),
            None
        );
        // A character literal holding a quote before a field read; a parameter the
        // header does not show; a `throws` with a note after it; a class of no package.
        assert_eq!(
            prologue_call(
                &src.replace("super(v3, v2);", "super(g('\"', COUNT, v2), v3);"),
                &params,
                &[],
                "p",
                &|_| false
            ),
            None
        );
        assert!(
            prologue_call(
                &src.replace("super(v3, v2);", "super(g('\"', null, v2), v3);"),
                &params,
                &[],
                "p",
                &|_| false
            )
            .is_some()
        );
        assert_eq!(
            prologue_call(
                &src.replace("(v2, r0)", "(v1, r0)"),
                &params,
                &["v1".to_string()],
                "p",
                &|_| false
            ),
            None
        );
        assert_eq!(
            prologue_method("p", &texts, &params, &args, ret, " throws t.X /* note */"),
            None
        );
        // A name of no package: maybe a type variable, refused.
        assert_eq!(
            prologue_method("p", &texts, &params, &args, ret, " throws Fail"),
            None
        );
        // Literals' insides, escapes read; one not closed.
        assert_eq!(
            without_literals("g(\"a\\\"b(\", '\\'', c)").as_deref(),
            Some("g(\"\", '', c)")
        );
        assert_eq!(without_literals("g(\"a"), None);
        // A `throws` naming a type variable.
        assert_eq!(
            prologue_method("p", &texts, &params, &args, ret, " throws E"),
            None
        );
        // The literal read again after the act.
        assert_eq!(
            prologue_call(
                &src.replace("        return;\n", "        g(r0);\n"),
                &params,
                &[],
                "p",
                &|_| false
            ),
            None
        );
        // Something computed before the parameter read; an act after a value set; a
        // parameter set; a temporary or `this` read; a type variable.
        assert_eq!(
            prologue_call(
                &src.replace("super(v3, v2);", "super(a(), v3);"),
                &params,
                &[],
                "p",
                &|_| false
            ),
            None
        );
        assert_eq!(
            prologue_call(
                &src.replace(
                    "        r0 = \"source\";\n",
                    "        r0 = \"source\";\n        r5 = v2.trim();\n"
                )
                .replace("super(v3, v2);", "super(v3, r5);"),
                &params,
                &[],
                "p",
                &|_| false
            ),
            None
        );
        assert_eq!(
            prologue_call(
                &more.replace("super(v3, r1);", "f(v2);\n        super(v3, r1);"),
                &params,
                &[],
                "p",
                &|_| false
            ),
            None
        );
        assert_eq!(
            prologue_call(
                &src.replace("        return;\n", "        v2 = null;\n"),
                &params,
                &[],
                "p",
                &|_| false
            ),
            None
        );
        assert_eq!(
            prologue_call(
                &src.replace("(v2, r0)", "(v2, r9)"),
                &params,
                &[],
                "p",
                &|_| { false }
            ),
            None
        );
        assert_eq!(
            prologue_call(
                &src.replace("(v2, r0)", "(this, r0)"),
                &params,
                &[],
                "p",
                &|_| false
            ),
            None
        );
        let generic = vec![
            ("v2".to_string(), "T".to_string()),
            ("v3".to_string(), "int".to_string()),
        ];
        assert_eq!(prologue_method("p", &texts, &generic, &args, ret, ""), None);
        assert_eq!(
            declared_params(
                "    public Foo(java.util.Map<K, V> v2, int... v3) throws t.X {\n        /* registers: 4 */\n"
            ),
            Some((
                vec!["v2".to_string(), "v3".to_string()],
                vec!["java.util.Map<K, V>".to_string(), "int...".to_string()],
                " throws t.X".to_string()
            ))
        );
        // A block after a method with an empty body: not its header.
        assert_eq!(
            declared_params("    void a(int v1) {\n    }\n\n    static {\n"),
            None
        );
        // A register named after a name: dropped when asked.
        let header = "    void a(java.lang.Object x /* v1 */, int y /* v2 */) {
";
        assert_eq!(declared_params(header), None);
        assert_eq!(
            named_params("    void a(java.lang.Object x /* v1 */, int y /* v2 */) {\n"),
            Some((
                vec!["x".to_string(), "y".to_string()],
                vec!["java.lang.Object".to_string(), "int".to_string()],
                String::new()
            ))
        );
    }

    #[test]
    fn late_constructor_calls() {
        let made = |t: &str| {
            t.split_once(".<init>(")
                .and_then(|(_, r)| r.split_once("); /* "))
                .map(|(a, _)| format!("new a.B({a})"))
        };
        let src = "        r0 = new a.B(); /* not initialized */\n        L0010: {\n            r1 = 2;\n        }\n        r0.<init>(r1, \"x\"); /* a.B */\n        return r0;\n";
        assert_eq!(
            late_new(src, &made).as_deref(),
            Some(
                "        L0010: {\n            r1 = 2;\n        }\n        r0 = new a.B(r1, \"x\");\n        return r0;\n"
            )
        );
        // Not a call the writer could make a `new` of; read between; two `new`s; two
        // calls; another type.
        assert_eq!(late_new(src, &|_| None), None);
        assert_eq!(late_new(&src.replace("r1 = 2;", "r1 = r0;"), &made), None);
        assert_eq!(
            late_new(
                &src.replace(
                    "        return r0;\n",
                    "        r0 = new a.B(); /* not initialized */\n"
                ),
                &made
            ),
            None
        );
        assert_eq!(
            late_new(
                &src.replace("        return r0;\n", "        r0.<init>(); /* a.B */\n"),
                &made
            ),
            None
        );
        assert_eq!(
            late_new(
                &src.replace("new a.B(); /* not", "new a.C(); /* not"),
                &made
            ),
            None
        );
        // The call before the `new` (a loop's back edge).
        assert_eq!(
            late_new(
                "        r0.<init>(); /* a.B */\n        r0 = new a.B(); /* not initialized */\n",
                &made
            ),
            None
        );
        // Through a copy: both go; the copied one read again, or the copy set twice.
        let copied = src
            .replace(
                "            r1 = 2;\n",
                "            r1 = 2;\n            r5 = r0;\n",
            )
            .replace("r0.<init>", "r5.<init>")
            .replace("return r0;", "return r5;");
        assert_eq!(
            late_new(&copied, &made).as_deref(),
            Some(
                "        L0010: {\n            r1 = 2;\n        }\n        r5 = new a.B(r1, \"x\");\n        return r5;\n"
            )
        );
        assert_eq!(
            late_new(&copied.replace("return r5;", "return r0;"), &made),
            None
        );
        assert_eq!(
            late_new(
                &copied.replace("            r1 = 2;\n", "            r5 = r1;\n"),
                &made
            ),
            None
        );
        assert_eq!(
            late_new(&copied.replace("r1 = 2;", "r1 = r5;"), &made),
            None
        );
        // Five copies: too many.
        let five = src
            .replace(
                "            r1 = 2;\n",
                "            r1 = 2;\n            r4 = r0;\n            r5 = r4;\n            r6 = r5;\n            r7 = r6;\n            r8 = r7;\n",
            )
            .replace("r0.<init>", "r8.<init>")
            .replace("return r0;", "return r8;");
        assert_eq!(late_new(&five, &made), None);
        assert!(
            late_new(
                &five
                    .replace("            r8 = r7;\n", "")
                    .replace("r8.<init>", "r7.<init>")
                    .replace("return r8;", "return r7;"),
                &made
            )
            .is_some()
        );
        // A text recorded twice: neither.
        let mut map = std::collections::HashMap::new();
        record_once(&mut map, "a".to_string(), "1".to_string());
        record_once(&mut map, "b".to_string(), "2".to_string());
        record_once(&mut map, "a".to_string(), "3".to_string());
        assert_eq!(map.get("a"), Some(&None));
        assert_eq!(map.get("b"), Some(&Some("2".to_string())));
        // Two copies; out of order.
        let twice = src
            .replace(
                "            r1 = 2;\n",
                "            r1 = 2;\n            r4 = r0;\n            r5 = r4;\n",
            )
            .replace("r0.<init>", "r5.<init>")
            .replace("return r0;", "return r5;");
        assert_eq!(
            late_new(&twice, &made).as_deref(),
            Some(
                "        L0010: {\n            r1 = 2;\n        }\n        r5 = new a.B(r1, \"x\");\n        return r5;\n"
            )
        );
        assert_eq!(
            late_new(
                &twice.replace(
                    "r4 = r0;\n            r5 = r4;",
                    "r5 = r4;\n            r4 = r0;"
                ),
                &made
            ),
            None
        );
        // A copy in the middle of the chain read again.
        let again = twice.replace(
            "        return r5;\n",
            "        x(r4);\n        return r5;\n",
        );
        assert_eq!(late_new(&again, &made), None);
        // Two `new`s of the variable called on (after the call), and a copy into it:
        // neither.
        let two = twice.replace("        return r5;\n", "        return r5;\n        r5 = new a.B(); /* not initialized */\n        r5 = new a.B(); /* not initialized */\n");
        assert_eq!(late_new(&two, &made), None);
        // The copy read between it and the call; the copy before the `new`; not a
        // variable.
        assert_eq!(
            late_new(
                &copied.replace(
                    "        }\n        r5.<init>",
                    "            r1 = r5;\n        }\n        r5.<init>"
                ),
                &made
            ),
            None
        );
        let before = "        r5 = r0;\n        r0 = new a.B(); /* not initialized */\n        r5.<init>(); /* a.B */\n        return r5;\n";
        assert_eq!(late_new(before, &made), None);
        assert_eq!(
            late_new(
                "        r0[1] = new a.B(); /* not initialized */\n        r0[1].<init>(); /* a.B */\n",
                &made
            ),
            None
        );
    }

    #[test]
    fn raw_calls() {
        let names = ["v1".to_string(), "v2".to_string(), "v3".to_string()];
        let types = [
            "kotlin.jvm.functions.Function1<? super T, kotlin.Unit>".to_string(),
            "java.util.List<T>".to_string(),
            "java.util.Map<?, ? extends a.B<?>>[]".to_string(),
        ];
        let f = |b: &str| raw_receivers(b, &names, &types);
        assert_eq!(
            f("        r2 = v1.invoke(r1);\n        v1.x = v1;\n        v1.b(r2, v1.c());\n        v5 = v1.d();\n        return v1.e();\n        a(v1.f());\n        v11.c();\n").as_deref(),
            Some("        r2 = ((kotlin.jvm.functions.Function1) v1).invoke(r1);\n        v1.x = v1;\n        ((kotlin.jvm.functions.Function1) v1).b(r2, v1.c());\n        v5 = v1.d();\n        return v1.e();\n        a(v1.f());\n        v11.c();\n")
        );
        assert_eq!(f("        v2.e();\n        v3.clone();\n"), None);
        // A call on its value; a call in a literal; varargs.
        assert_eq!(
            f("        r2 = v1.get(r1).size();\n        v1.a(r1).b();\n"),
            None
        );
        assert!(f("        v1.a(\"x);\", r1);\n").is_some());
        let va = ["java.lang.Class<?>...".to_string()];
        assert_eq!(
            raw_receivers("        v1.clone();\n", &names[..1], &va),
            None
        );
        assert_eq!(raw_type("a.B<? super C>.D<E<F>>").as_deref(), Some("a.B.D"));
        assert_eq!(raw_type("a.B<C"), None);
        assert_eq!(raw_type("a.B>"), None);
    }

    #[test]
    fn argument_lists() {
        let v = |t: &str| {
            split_args(t).map(|a| a.iter().map(|x| x.trim().to_string()).collect::<Vec<_>>())
        };
        assert_eq!(
            v("a, \"x,\\\"(\", ',','\\\'', f(b, c), d[1, 2]"),
            Some(vec![
                "a".to_string(),
                "\"x,\\\"(\"".to_string(),
                "','".to_string(),
                "'\\\''".to_string(),
                "f(b, c)".to_string(),
                "d[1, 2]".to_string(),
            ])
        );
        assert_eq!(v(""), Some(vec![]));
        assert_eq!(v("a, \"b"), None);
        assert_eq!(v("a), b("), None);
        assert_eq!(v("f(a, b"), None);
    }

    #[test]
    fn uses_cast() {
        let methods: VarSlots = [
            (
                ("put".to_string(), 2),
                Some(vec![Some("K".to_string()), Some("V".to_string())]),
            ),
            (("size".to_string(), 0), Some(vec![])),
            (("at".to_string(), 1), Some(vec![None])),
            (("two".to_string(), 1), None),
            (
                ("this".to_string(), 2),
                Some(vec![Some("T".to_string()), None]),
            ),
        ]
        .into_iter()
        .collect();
        let fields: HashMap<String, Option<String>> = [
            ("value".to_string(), Some("T".to_string())),
            ("n".to_string(), None),
        ]
        .into_iter()
        .collect();
        let names = vec!["v1".to_string(), "v2".to_string()];
        let types = vec![
            "java.lang.Object".to_string(),
            "java.lang.String".to_string(),
        ];
        let f = |b: &str, shadowed: &[&str]| {
            let sh: Vec<String> = shadowed.iter().map(|s| s.to_string()).collect();
            cast_uses(b, &names, &types, &methods, &fields, &sh)
        };
        let src = "        java.lang.Object r1;\n        java.lang.String r2;\n        int r3;\n        r1 = v2.get();\n            this.put(r1, v1);\n        r3 = this.put(r2, r1);\n        return this.put(v2, r1);\n        this.value = v1;\n        this.value = r2;\n        this.n = r1;\n";
        assert_eq!(
            f(src, &[]).as_deref(),
            Some(
                "        java.lang.Object r1;\n        java.lang.String r2;\n        int r3;\n        r1 = v2.get();\n            this.put((K) r1, (V) v1);\n        r3 = this.put(r2, (V) r1);\n        return this.put(v2, (V) r1);\n        this.value = (T) v1;\n        this.value = r2;\n        this.n = r1;\n"
            )
        );
        // A type variable of the method itself; one method of two; a slot of no variable;
        // a call not alone; another receiver; a local declared twice.
        assert_eq!(f(src, &["K", "V", "T"]), None);
        for other in [
            "        this.two(r1);\n",
            "        this.at(r1);\n",
            "        x(this.put(r1, r1));\n",
            "        r3 = this.put(r1, r1) + 1;\n",
            "        v2.put(r1, r1);\n",
            "        this.put(r1.a(), v2);\n",
        ] {
            let b = format!("        java.lang.Object r1;\n{other}");
            assert_eq!(f(&b, &[]), None, "{other}");
        }
        let twice = "        java.lang.Object r1;\n        java.lang.String r1;\n        this.put(r1, r1);\n";
        assert_eq!(f(twice, &[]), None);
        // A choice with `null`: each local cast; with a call, ` : ` in a literal, two
        // choices, or `null` alone: left.
        assert_eq!(
            f(
                "        java.lang.Object r1;\n        this(r1, (v2 & 2) != 0 ? null : r1);\n",
                &[]
            )
            .as_deref(),
            Some(
                "        java.lang.Object r1;\n        this((T) r1, (v2 & 2) != 0 ? null : r1);\n"
            )
        );
        assert_eq!(
            f(
                "        java.lang.Object r1;\n        this.put(r1, v2 != null ? r1 : null);\n",
                &[]
            )
            .as_deref(),
            Some(
                "        java.lang.Object r1;\n        this.put((K) r1, v2 != null ? (V) r1 : null);\n"
            )
        );
        for other in [
            "        this.put(v2, x ? r1.a() : null);\n",
            "        this.put(v2, x ? null : null);\n",
            "        this.put(v2, x.equals(\" : \") ? r1 : null);\n",
            "        this.put(v2, x ? y ? r1 : null : null);\n",
            "        this.put(v2, x ? v2 : r1);\n",
        ] {
            let b = format!("        java.lang.Object r1;\n{other}");
            assert_eq!(f(&b, &[]), None, "{other}");
        }
        // A constructor call `this(..)`: cast; not alone, or `this.this(..)`: left.
        let ctor = "        java.lang.Object r1;\n        this(r1, r1);\n";
        assert_eq!(
            f(ctor, &[]).as_deref(),
            Some("        java.lang.Object r1;\n        this((T) r1, r1);\n")
        );
        for other in [
            "        return this(r1, r1);\n",
            "        r1 = this(r1, r1);\n",
            "        this.this(r1, r1);\n",
        ] {
            let b = format!("        java.lang.Object r1;\n{other}");
            assert_eq!(f(&b, &[]), None, "{other}");
        }
    }

    #[test]
    fn this_aliases_written_this() {
        let head = "        a.B r0;\n        int r1;\n";
        let body = "        r0 = this;\n        r0.f(\"r0\");\n        r1 = r0.r0;\n";
        assert_eq!(
            this_alias(body, head, "a.B"),
            Some((
                "        this.f(\"r0\");\n        r1 = this.r0;\n".to_string(),
                "r0".to_string()
            ))
        );
        // Another type; set twice, or set otherwise too; named in the head again; set to
        // something else.
        assert_eq!(this_alias(body, head, "a.C"), None);
        let twice = format!("{body}        r0 = this;\n");
        assert_eq!(this_alias(&twice, head, "a.B"), None);
        let other = format!("{body}        r0 = r2;\n");
        assert_eq!(this_alias(&other, head, "a.B"), None);
        let entry = format!("{head}        r0 = v1;\n");
        assert_eq!(this_alias(body, &entry, "a.B"), None);
        assert_eq!(this_alias("        r0 = x(this);\n", head, "a.B"), None);
    }

    #[test]
    fn sneaky_throws_guarded_catches() {
        let checked = |t: &str| t == "java.lang.Throwable";
        let guarded = |t: &str| t == "java.io.IOException";
        let f = |b: &str| sneaky_throws(b, &[], &[], &checked, &|_| false, &guarded, "$s");
        // A catch of a guarded type not rethrowing: written.
        let plain = "        java.lang.Throwable r0;\n        try {\n            throw r0;\n        } catch (java.io.IOException e) {\n            x(e);\n        }\n";
        assert!(f(plain).is_some_and(|b| b.contains("            throw $s(r0);")));
        // Rethrowing its parameter, also in a deeper block: left.
        let rethrow = plain.replace("            x(e);", "            throw e;");
        assert_eq!(f(&rethrow), None);
        let deep = plain.replace(
            "            x(e);",
            "            if (y) {\n                throw e;\n            }",
        );
        assert_eq!(f(&deep), None);
        // A type neither free nor guarded: left.
        assert_eq!(f(&plain.replace("java.io.IOException", "a.Other")), None);
    }

    #[test]
    fn sneaky_throws_are_written() {
        let checked = |t: &str| matches!(t, "java.lang.Throwable" | "java.io.IOException");
        let names = vec!["v1".to_string()];
        let types = vec!["java.io.IOException".to_string()];
        let free = |t: &str| matches!(t, "java.lang.Exception" | "java.lang.RuntimeException");
        let f = |b: &str| sneaky_throws(b, &names, &types, &checked, &free, &|_| false, "$s");
        let b = "        java.lang.Throwable r0;\n        java.lang.RuntimeException r1;\n        if (r0 == null) {\n            throw r0;\n        }\n        throw v1;\n        throw r1;\n        throw new java.io.IOException(r2);\n        throw new java.lang.IllegalStateException();\n        throw e;\n";
        assert_eq!(
            f(b).as_deref(),
            Some(
                "        java.lang.Throwable r0;\n        java.lang.RuntimeException r1;\n        if (r0 == null) {\n            throw $s(r0);\n        }\n        throw $s(v1);\n        throw r1;\n        throw $s(new java.io.IOException(r2));\n        throw new java.lang.IllegalStateException();\n        throw e;\n"
            )
        );
        // In a `try` body: left; in its `catch` and after it: written.
        let t = "        java.lang.Throwable r0;\n        try {\n            if (r0 == null) {\n                throw r0;\n            }\n        } catch (java.lang.Throwable e) {\n            throw r0;\n        }\n        throw r0;\n";
        assert_eq!(
            f(t).as_deref(),
            Some(
                "        java.lang.Throwable r0;\n        try {\n            if (r0 == null) {\n                throw r0;\n            }\n        } catch (java.lang.Throwable e) {\n            throw $s(r0);\n        }\n        throw $s(r0);\n"
            )
        );
        // A `try` whose catches are all free: written in it; one of another type, and one
        // around a free one: left. Two `try` statements one after the other.
        let free_try = "        java.lang.Throwable r0;\n        try {\n            throw r0;\n        } catch (java.lang.Exception | java.lang.RuntimeException e) {\n        } finally {\n        }\n        try {\n            throw r0;\n        } catch (java.io.IOException e) {\n        } catch (java.lang.Exception e) {\n        }\n        try {\n            try {\n                throw r0;\n            } catch (java.lang.Exception e) {\n            }\n        } catch (java.io.IOException e) {\n        }\n";
        assert_eq!(
            f(free_try).as_deref(),
            Some(
                "        java.lang.Throwable r0;\n        try {\n            throw $s(r0);\n        } catch (java.lang.Exception | java.lang.RuntimeException e) {\n        } finally {\n        }\n        try {\n            throw r0;\n        } catch (java.io.IOException e) {\n        } catch (java.lang.Exception e) {\n        }\n        try {\n            try {\n                throw r0;\n            } catch (java.lang.Exception e) {\n            }\n        } catch (java.io.IOException e) {\n        }\n"
            )
        );
        // A blank line in a `try` body; a `try` whose clauses are not read to their end.
        let blank = "        java.lang.Throwable r0;\n        try {\n\n            throw r0;\n        } catch (java.lang.Exception e) {\n        }\n";
        assert!(f(blank).is_some_and(|t| t.contains("throw $s(r0);")));
        let open = "        java.lang.Throwable r0;\n        try {\n            throw r0;\n";
        assert_eq!(f(open), None);
        let bare =
            "        java.lang.Throwable r0;\n        try {\n            throw r0;\n        }\n";
        assert_eq!(f(bare), None);
        // A generic `new`: left.
        assert_eq!(f("        throw new a.E<java.lang.String>(r1);\n"), None);
        // Nested `try` bodies; a local declared twice; nothing to write.
        let n = "        java.lang.Throwable r0;\n        try {\n            try {\n                x();\n            } finally {\n                throw r0;\n            }\n        } catch (java.lang.Throwable e) {\n        }\n";
        assert_eq!(f(n), None);
        assert_eq!(
            f("        java.lang.Throwable r0;\n        java.lang.String r0;\n        throw r0;\n"),
            None
        );
        assert!(sneaky_method("$s").contains("<X extends java.lang.Throwable> java.lang.RuntimeException $s(java.lang.Throwable v0) throws X {"));
    }

    #[test]
    fn raw_uses_are_cast() {
        let names = vec!["v1".to_string(), "v2".to_string(), "v3".to_string()];
        let types = vec![
            "a.F<? extends a.X>".to_string(),
            "java.util.List<? super T>".to_string(),
            "a.G<? extends T>[]".to_string(),
        ];
        let c = |n: &str, ps: &[&str], r: &str| -> Called {
            (
                n.to_string(),
                ps.iter().map(|p| p.to_string()).collect(),
                r.to_string(),
            )
        };
        let calls = vec![
            c("<init> b.Own", &["java.lang.Object"], "void"),
            c("<init> b.Sup", &["a.F", "int"], "void"),
            c("m", &["a.F", "java.lang.Object", "java.util.List"], "void"),
            c("n", &["java.lang.Object", "java.util.Collection"], "void"),
            c("invoke", &["java.lang.Object"], "java.lang.Object"),
            c("k", &["a.F"], "a.Y"),
            c("<init> a.C", &["java.lang.Object"], "void"),
            c("<init> a.D", &["a.F"], "void"),
            c("q", &["a.F"], "void"),
            c("q", &["java.lang.Object"], "void"),
            c("y", &["a.F"], "a.Z"),
            c("z", &["java.lang.Object"], "void"),
        ];
        let f = |b: &str| raw_uses(b, "", &names, &types, &calls, ("b.Own", Some("b.Sup")));
        let decls =
            "        java.lang.Object r1;\n        a.C r2;\n        a.X r4;\n        a.Y r5;\n";
        let b = format!(
            "{decls}        this.f = v1;\n        a.B.g = v2;\n        r0 = v1;\n        return v2;\n        x.m(v1, r0, v2);\n        x.n(r0, v2);\n        r1 = ((a.F) v1).invoke(v2);\n        r4 = x.k(v1);\n        r5 = x.k(v1);\n        super(v1, 0);\n        r2 = new a.C(v1);\n        x.y(v1).z(r0);\n        r3 = x.m(v1) + 1;\n        x.m(\"(\", v1);\n        throw new E(v1);\n        this.g = x.k(v1);\n        x.q(v1);\n        return v3;\n        x.n(v3, v2);\n        x.n(v1, v2);\n"
        );
        assert_eq!(
            f(&b),
            Some(format!(
                "{decls}        this.f = (a.F) v1;\n        a.B.g = (java.util.List) v2;\n        r0 = v1;\n        return (java.util.List) v2;\n        x.m(v1, r0, v2);\n        x.n(r0, (java.util.Collection) v2);\n        r1 = ((a.F) v1).invoke((java.lang.Object) v2);\n        r4 = x.k(v1);\n        r5 = x.k((a.F) v1);\n        super((a.F) v1, 0);\n        r2 = new a.C((java.lang.Object) v1);\n        x.y(v1).z(r0);\n        r3 = x.m(v1) + 1;\n        x.m(\"(\", v1);\n        throw new E(v1);\n        this.g = x.k(v1);\n        x.q(v1);\n        return v3;\n        x.n(v3, (java.util.Collection) v2);\n        x.n(v1, v2);\n"
            ))
        );
        assert_eq!(f("        return r0;\n"), None);
        assert_eq!(
            raw_uses(
                "        return v1;\n",
                "",
                &names[..1],
                &["a.F".to_string()],
                &calls,
                ("b.Own", None)
            ),
            None
        );
        // Constructors by their class: `this`, `super` (none without a superclass), `new`.
        assert_eq!(
            f("        this(v1);\n        new a.D(v1);\n").as_deref(),
            Some("        this((java.lang.Object) v1);\n        new a.D((a.F) v1);\n")
        );
        assert_eq!(
            raw_uses(
                "        super(v1, 0);\n",
                "",
                &names,
                &types,
                &calls,
                ("b.Own", None)
            ),
            None
        );
        // A method the instructions do not call by that name and count.
        assert_eq!(f("        x.w(v1);\n"), None);
        // A constructor of a type written with arguments: not a name.
        assert_eq!(f("        new a.C<a.X>(v1);\n"), None);
        // A temporary the head declares.
        assert_eq!(
            raw_uses(
                "        r5 = x.k(v1);\n",
                "        a.Y r5;\n",
                &names,
                &types,
                &calls,
                ("b.Own", None)
            )
            .as_deref(),
            Some("        r5 = x.k((a.F) v1);\n")
        );
    }

    #[test]
    fn literals_and_bare_calls() {
        let id = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
        assert_eq!(
            outside_literals(
                "r0 = b.I.x + \"b.I.x\" + 'b' + xb.I.x + b.I.xy + c.b.I.x;",
                "b.I.x",
                "x",
                id
            ),
            "r0 = x + \"b.I.x\" + 'b' + xb.I.x + b.I.xy + c.b.I.x;"
        );
        assert_eq!(
            outside_literals("r0 = \"a\\\"b.I.x\";", "b.I.x", "x", id),
            "r0 = \"a\\\"b.I.x\";"
        );
        for t in [
            "r0 = f();",
            "f(r0);",
            "r0 = b.I.g(r1);",
            "if (r0 == null) g();",
        ] {
            assert!(calls_unqualified(t, "b.I"), "{t}");
        }
        for t in [
            "r0 = a.f();",
            "r0 = new a.T(r1);",
            "if (r0 == null) break L1;",
            "r0 = \"f()\";",
            "r0 = (a.T) r1;",
            "r0 = c.b.I.g();",
            "r0 = new b.I.A();",
            "while (true) {",
        ] {
            assert!(!calls_unqualified(t, "b.I"), "{t}");
        }
    }

    #[test]
    fn interface_inits_are_moved() {
        let m = "\n    public static final a.T x;\n    public static final int k = 1;\n    /* renamed */ public static final java.util.Map<a.K, a.V> y;\n    public static final a.T z;\n\n    static {\n        /* registers: 1 */\n        a.T r0;\n        r0 = new a.T();\n        x = r0;\n        r0 = b.I.x;\n        y = c.I.x;\n        r0 = b.I.xy;\n    }\n\n    public abstract void f();\n";
        assert_eq!(
            interface_init(m, "b.I").as_deref(),
            Some(
                "\n    public static final a.T x = $Init.x;\n    public static final int k = 1;\n    /* renamed */ public static final java.util.Map<a.K, a.V> y = $Init.y;\n    public static final a.T z;\n\n    final class $Init {\n        static a.T x;\n        static java.util.Map<a.K, a.V> y;\n\n        static {\n            /* registers: 1 */\n            a.T r0;\n            r0 = new a.T();\n            x = r0;\n            r0 = x;\n            y = c.I.x;\n            r0 = b.I.xy;\n        }\n    }\n\n    public abstract void f();\n"
            )
        );
        // No field assigned, two blocks, a member named as the class, no block.
        assert_eq!(
            interface_init(
                "    public static final a.T x;\n    static {\n        f();\n    }\n",
                "b.I"
            ),
            None
        );
        let two = "    public static final a.T x;\n    static {\n        x = r0;\n    }\n    static {\n    }\n";
        assert_eq!(interface_init(two, "b.I"), None);
        let named = "    public static final a.T x;\n    static {\n        x = $Init.r;\n    }\n";
        assert_eq!(interface_init(named, "b.I"), None);
        assert_eq!(
            interface_init("    public static final a.T x;\n", "b.I"),
            None
        );
        // A block calling the interface's own method, by a bare or its qualified name.
        let own =
            "    public static final a.T x;\n    static {\n        x = r0;\n        f();\n    }\n";
        assert_eq!(interface_init(own, "b.I"), None);
        let own = "    public static final a.T x;\n    static {\n        x = b.I.g(r0);\n    }\n";
        assert_eq!(interface_init(own, "b.I"), None);
        // The static method rethrowing unchecked reads no field: moved.
        let sneaky = "    public static final a.T x;\n    static {\n        x = r0;\n        throw $sneakyThrow($e);\n    }\n";
        assert!(interface_init(sneaky, "b.I").is_some());
    }

    #[test]
    fn boolean_operands() {
        let b = |t: &str, have: Option<&str>, res: &str, op: &str| {
            bool_operand(
                t.to_string(),
                have.map(str::to_string),
                &Some(res.to_string()),
                op,
            )
        };
        // A boolean result of a logical operator: literals.
        assert_eq!(b("1", None, "boolean", "&"), "true");
        assert_eq!(b("0", Some("int"), "boolean", "|"), "false");
        assert_eq!(b("r1", Some("boolean"), "boolean", "&"), "r1");
        assert_eq!(b("r1", Some("long"), "boolean", "&"), "r1");
        assert_eq!(b("r1", Some("int"), "boolean", "+"), "r1");
        // An int result: a boolean 1 or 0, a literal written so.
        assert_eq!(b("r1", Some("boolean"), "int", "+"), "(r1 ? 1 : 0)");
        assert_eq!(b("1", Some("boolean"), "int", "+"), "1");
        assert_eq!(b("true", Some("boolean"), "long", "&"), "1");
        assert_eq!(b("0", Some("boolean"), "int", "|"), "0");
        assert_eq!(b("false", Some("boolean"), "byte", "-"), "0");
        assert_eq!(b("r1", Some("int"), "int", "+"), "r1");
        // A whole boolean expression with an integral operand: `|` per operand, `&` and `^`
        // on the values (2 & 1 is false).
        let full = |x: &str, xt: &str, y: &str, yt: Option<&str>, res: &str, op: &str| {
            bool_expr(
                x.to_string(),
                Some(xt.to_string()),
                y.to_string(),
                yt.map(str::to_string),
                &Some(res.to_string()),
                op,
            )
        };
        let e = |x: &str, xt: &str, y: &str, yt: Option<&str>, res: &str, op: &str| {
            full(x, xt, y, yt, res, op).0
        };
        // The operands as they are given with the boolean ones only.
        assert_eq!(
            full("r0", "int", "r1", Some("int"), "boolean", "|")
                .1
                .as_deref(),
            Some("r0 | r1")
        );
        assert_eq!(full("r0", "int", "r1", Some("int"), "int", "|").1, None);
        assert_eq!(
            e("r0", "int", "r1", Some("int"), "boolean", "&"),
            "(r0 & r1) != 0"
        );
        assert_eq!(
            e("r0", "char", "r1", Some("boolean"), "boolean", "^"),
            "(r0 ^ (r1 ? 1 : 0)) != 0"
        );
        assert_eq!(e("r0", "int", "1", None, "boolean", "^"), "(r0 ^ 1) != 0");
        assert_eq!(
            e("r0", "byte", "true", None, "boolean", "&"),
            "(r0 & 1) != 0"
        );
        assert_eq!(
            e("r0", "boolean", "false", None, "boolean", "&"),
            "r0 & false"
        );
        assert_eq!(
            e("r0", "int", "r1", Some("boolean"), "boolean", "|"),
            "(r0 != 0) | r1"
        );
        assert_eq!(
            e("r0", "short", "0", None, "boolean", "|"),
            "(r0 != 0) | false"
        );
        assert_eq!(
            e("r0", "int", "1", None, "boolean", "|"),
            "(r0 != 0) | true"
        );
        assert_eq!(
            e("r0", "boolean", "r1", Some("int"), "boolean", "&"),
            "((r0 ? 1 : 0) & r1) != 0"
        );
        assert_eq!(e("r0", "int", "r1", Some("int"), "int", "&"), "r0 & r1");
        assert_eq!(e("r0", "int", "r1", Some("int"), "boolean", "+"), "r0 + r1");
        assert_eq!(
            e("r0", "long", "r1", Some("long"), "boolean", "&"),
            "r0 & r1"
        );
    }

    #[test]
    fn booleans_and_ints() {
        assert_eq!(
            bool_int("int", Some("boolean"), "v0", false).as_deref(),
            Some("(v0 ? 1 : 0)")
        );
        assert_eq!(
            bool_int("byte", Some("boolean"), "a == b", false).as_deref(),
            Some("((a == b) ? (byte) 1 : (byte) 0)")
        );
        assert_eq!(
            bool_int("boolean", Some("int"), "r1", false).as_deref(),
            Some("r1 != 0")
        );
        assert_eq!(
            bool_int("boolean", Some("char"), "a & b", false).as_deref(),
            Some("(a & b) != 0")
        );
        // Literals, as their use takes them; the same types; unknown ones.
        assert_eq!(bool_int("boolean", Some("int"), "false", false), None);
        assert_eq!(bool_int("int", Some("boolean"), "1", false), None);
        assert_eq!(bool_int("int", Some("int"), "v0", false), None);
        assert_eq!(bool_int("long", Some("boolean"), "v0", false), None);
        assert_eq!(bool_int("boolean", None, "v0", false), None);
        // A field or array element keeps the low 8 bits.
        assert_eq!(
            bool_int("boolean", Some("int"), "r1", true).as_deref(),
            Some("(r1 & 0xff) != 0")
        );
        assert_eq!(
            bool_int("boolean", Some("int"), "a | b", true).as_deref(),
            Some("((a | b) & 0xff) != 0")
        );
    }

    #[test]
    fn quiet_super_goes_first() {
        let f = |pre: &str, call: &str| quiet_super_first(&format!("{pre}        {call}\n"), true);
        // Not pure: only fields set.
        assert_eq!(
            quiet_super_first("        a.B.check(v1);\n        super();\n", false),
            None
        );
        // Fields set and statements not naming `this`: after the call.
        assert_eq!(
            f(
                "        this.o = v1;\n        r0 = \"o\";\n        a.B.check(v1, r0);\n",
                "super(v2);"
            )
            .as_deref(),
            Some(
                "        super(v2);\n        this.o = v1;\n        r0 = \"o\";\n        a.B.check(v1, r0);\n"
            )
        );
        // Not past a statement naming `this`, leaving the body, setting what is passed, in
        // a block, or before `this(...)`.
        for pre in [
            "        r0 = this.o;\n",
            "        a.B.check(this);\n",
            "        throw r0;\n",
            "        return;\n",
            "        goto L0004;\n",
            "        r3 = a.B.f(v3);\n",
            "        if (v1 == null) {\n            a.B.check(v1);\n        }\n",
            "            a.B.check(v1);\n",
            "        do {\n            a.B.check(v1);\n        } while (v1 == null);\n",
        ] {
            assert_eq!(f(pre, "super(r3);"), None, "{pre}");
        }
        assert_eq!(f("        a.B.check(v1);\n", "this(v2);"), None);
        // An array's elements given in braces.
        assert!(f("        r0 = new int[]{1, 2};\n", "super();").is_some());
    }

    #[test]
    fn whole_words() {
        assert!(names_word("throw $e;", "$e"));
        assert!(names_word("$e = 1;", "$e"));
        assert!(!names_word("this.$event = 1; a$e = 2;", "$e"));
    }

    #[test]
    fn checked_calls_are_enclosed() {
        let thrown = vec![
            (
                "r0 = v1.read();".to_string(),
                vec!["java.io.IOException".into()],
            ),
            (
                "v1.close();".to_string(),
                vec!["java.io.IOException".into()],
            ),
            ("v1.size();".to_string(), vec!["a.Unchecked".into()]),
        ];
        let checked = |t: &str| t == "java.io.IOException";
        let f = |b: &str| checked_calls(b, &thrown, &checked, "$s");
        assert_eq!(
            f("        r0 = v1.read();\n        v1.size();\n").as_deref(),
            Some(
                "        try {\n            r0 = v1.read();\n        } catch (java.lang.Throwable $e) {\n            throw $s($e);\n        }\n        v1.size();\n"
            )
        );
        // Not in a `try` rethrowing its parameter, but in one that does not.
        let rethrown = "        try {\n            v1.close();\n        } catch (java.io.IOException e) {\n            throw e;\n        }\n";
        assert_eq!(f(rethrown), None);
        let kept = "        try {\n            v1.close();\n        } catch (java.io.IOException e) {\n            r0 = 1;\n        }\n";
        assert!(f(kept).is_some_and(|b| b.contains("    try {\n                v1.close();\n")));
        // After the `try`; nothing thrown that is checked; the name taken.
        let after = "        try {\n            r0 = 1;\n        } catch (java.io.IOException e) {\n            throw e;\n        }\n        v1.close();\n";
        assert!(f(after).is_some_and(|b| b.contains("$s($e)")));
        assert_eq!(f("        v1.size();\n"), None);
        assert_eq!(f("        v1.close();\n        $e = 1;\n"), None);
    }

    #[test]
    fn catches_are_catchable() {
        let checked = |t: &str| t.starts_with("c.");
        let b = "        try {\n            f();\n        } catch (c.A | u.B e) {\n            g();\n        } catch (c.C e) {\n        } finally {\n        }\n        try {\n            try {\n\n                h();\n            } catch (c.A e) {\n            }\n        } catch (u.B e) {\n        }\n        try {\n        } catch (c.A e) {\n        } catch (c.A | c.D e) {\n        }\n        x = 1;\n        } catch (c.E e) {\n";
        assert_eq!(
            catchable(b, &checked).as_deref(),
            Some(
                "        try {\n            if (false) throw (c.A) null;\n            if (false) throw (c.C) null;\n            f();\n        } catch (c.A | u.B e) {\n            g();\n        } catch (c.C e) {\n        } finally {\n        }\n        try {\n            try {\n                if (false) throw (c.A) null;\n\n                h();\n            } catch (c.A e) {\n            }\n        } catch (u.B e) {\n        }\n        try {\n            if (false) throw (c.A) null;\n            if (false) throw (c.D) null;\n        } catch (c.A e) {\n        } catch (c.A | c.D e) {\n        }\n        x = 1;\n        } catch (c.E e) {\n"
            )
        );
        assert_eq!(
            catchable(
                "        try {\n        } catch (u.B e) {\n        }\n",
                &checked
            ),
            None
        );
        assert_eq!(catchable("        f();\n", &checked), None);
        // A clause rethrowing its parameter: its types left; another clause's taken.
        let b = "        try {\n        } catch (c.A e) {\n            if (x) {\n                throw e;\n            }\n        } catch (c.B e) {\n            throw f;\n        }\n";
        assert_eq!(
            catchable(b, &checked).as_deref(),
            Some(
                "        try {\n            if (false) throw (c.B) null;\n        } catch (c.A e) {\n            if (x) {\n                throw e;\n            }\n        } catch (c.B e) {\n            throw f;\n        }\n"
            )
        );
        // Clauses past a statement of the same indentation are another `try`'s.
        assert_eq!(
            catchable(
                "        try {\n        }\n        g();\n        } catch (c.A e) {\n",
                &checked
            ),
            None
        );
    }

    #[test]
    fn returns_cast() {
        let body = "        java.lang.Object r1;\n        int r2;\n        T r3;\n        if (r2 != 0) {\n            return r1;\n        }\n        return r3;\n";
        assert_eq!(
            cast_returns(body, "T", &[], &[], &|_| Some("")).as_deref(),
            Some(
                "        java.lang.Object r1;\n        int r2;\n        T r3;\n        if (r2 != 0) {\n            return (T) r1;\n        }\n        return r3;\n"
            )
        );
        // Its check not known: through Object.
        assert_eq!(
            cast_returns(body, "T", &[], &[], &|_| Some("(java.lang.Object) ")).as_deref(),
            Some(
                "        java.lang.Object r1;\n        int r2;\n        T r3;\n        if (r2 != 0) {\n            return (T) (java.lang.Object) r1;\n        }\n        return r3;\n"
            )
        );
        assert_eq!(cast_returns(body, "T", &[], &[], &|_| None), None);
        // A comment naming it; no newline at the end.
        assert!(
            cast_returns(
                &body.replace("        T r3;\n", "        T r3;\n        // see r1;\n"),
                "T",
                &[],
                &[],
                &|_| Some("")
            )
            .is_some_and(|b| b.contains("return (T) r1;"))
        );
        assert_eq!(
            cast_returns(
                "        java.lang.Object r1;\n        return r1;",
                "T",
                &[],
                &[],
                &|_| Some("")
            )
            .as_deref(),
            Some("        java.lang.Object r1;\n        return (T) r1;")
        );
        // A primitive, the type itself, a parameter, an expression, declared twice.
        assert_eq!(
            cast_returns(
                &body.replace("return r1;", "return r2;"),
                "T",
                &[],
                &[],
                &|_| Some("")
            ),
            None
        );
        assert_eq!(
            cast_returns(
                &body.replace("return r1;", "return v1;"),
                "T",
                &[],
                &[],
                &|_| Some("")
            ),
            None
        );
        // A parameter: of the erased type, the type itself, a primitive.
        let param = |t: &str| {
            cast_returns(
                &body.replace("return r1;", "return v1;"),
                "T",
                &["v1".to_string()],
                &[t.to_string()],
                &|_| Some(""),
            )
        };
        assert!(param("java.lang.Object").is_some_and(|b| b.contains("return (T) v1;")));
        assert_eq!(param("T"), None);
        assert_eq!(param("int"), None);
        // One the erasure does not take: a cast a compiler would check.
        assert_eq!(
            cast_returns(body, "T", &[], &[], &|d| (d != "java.lang.Object")
                .then_some("")),
            None
        );
        assert_eq!(
            cast_returns(
                &body.replace("return r1;", "return r1.a;"),
                "T",
                &[],
                &[],
                &|_| Some("")
            ),
            None
        );
        assert_eq!(
            cast_returns(
                &body.replace("        int r2;\n", "        int r1;\n        int r2;\n"),
                "T",
                &[],
                &[],
                &|_| Some("")
            ),
            None
        );
        assert!(
            cast_returns(body, "T[]", &[], &[], &|_| Some(""))
                .is_some_and(|b| b.contains("return (T[]) r1;") && b.contains("return (T[]) r3;"))
        );
    }

    #[test]
    fn default_arguments() {
        let names: Vec<String> = ["v1", "v2", "v3", "v4", "v5", "v9"]
            .map(String::from)
            .to_vec();
        let f = |b: &str| default_args(b, &names);
        let src = "        r2 = v2 & 1;\n        if (r2 != 0) {\n            v1 = 0;\n        }\n        r3 = v3 & 0x2;\n        if (r3 != 0) {\n            v4 = null;\n        }\n        // line 63\n        this(v1, v4 + 1);\n        return;\n";
        assert_eq!(
            f(src),
            Some((
                "        // line 63\n        this((v2 & 1) != 0 ? 0 : v1, ((v3 & 0x2) != 0 ? null : v4) + 1);\n        return;\n".to_string(),
                vec!["r2".to_string(), "r3".to_string()]
            ))
        );
        // Read after the call; read before it; the mask set.
        // A value that computes: its group stays.
        assert!(
            f(&src.replace("v1 = 0;", "v1 = a();")).is_some_and(|(t, _)| t
                .contains("            v1 = a();\n")
                && t.contains("this(v1, "))
        );
        assert_eq!(
            f(&src.replace("        return;\n", "        b(v1);\n")),
            None
        );
        assert_eq!(
            f(&src.replace("        // line 63\n", "        b(v4);\n")),
            None
        );
        assert_eq!(
            f(&src.replace("        // line 63\n", "        v2 = 5;\n")),
            None
        );
        assert_eq!(f("        this(v1);\n"), None);
        // A name as the value, set by another group, or set elsewhere; the mask set
        // another way; a bit not a number.
        assert_eq!(
            f(&src.replace("v1 = 0;", "v1 = v4;")).map(|(t, _)| t.contains("? v4 :")),
            Some(false)
        );
        assert!(
            f(&src
                .replace("v1 = 0;", "v1 = v5;")
                .replace("        // line 63\n", "        v5 = a();\n"))
            .is_some_and(|(t, _)| t.contains("            v1 = v5;\n"))
        );
        assert_eq!(
            f(&src.replace("        // line 63\n", "        v2 >>= 1;\n")),
            None
        );
        assert_eq!(
            f(&src.replace("        // line 63\n", "        v2++;\n")),
            None
        );
        assert_eq!(
            f(&src.replace("r3 = v3 & 0x2;", "r3 = v3 & face;"))
                .map(|(t, _)| t.contains("(v3 & face)")),
            Some(false)
        );
        assert!(f(&src.replace("v1 = 0;", "v1 = v9;")).is_some_and(|(t, _)| t.contains("? v9 :")));
        // A value that computes, read in the call: its order kept, nothing between.
        let plain = src.replace("v4 + 1", "v4");
        assert_eq!(
            f(&plain.replace("v1 = 0;", "v1 = a();")).map(|(t, _)| t),
            Some("        // line 63\n        this((v2 & 1) != 0 ? a() : v1, (v3 & 0x2) != 0 ? null : v4);\n        return;\n".to_string())
        );
        assert!(
            f(&plain.replace("v1 = 0;", "v1 = FLAG;")).is_some_and(|(t, _)| t.contains("? FLAG :"))
        );
        // Through a temporary and a cast: of one type, through `Object`; not another.
        let through = |c: &str| {
            let v = format!("r5 = Q;\n            v4 = {c}r5;");
            f(&plain.replace("v4 = null;", &v)).map(|(t, _)| t)
        };
        assert!(through("(a.T) ").is_some_and(|t| t.contains("? (a.T) Q :")));
        assert!(
            through("(a.T) (java.lang.Object) ")
                .is_some_and(|t| t.contains("? (a.T) (java.lang.Object) Q :"))
        );
        assert!(through("(a.T) (b.U) ").is_some_and(|t| !t.contains("? (a.T)")));
        for other in [
            plain.replace("this(v1, v4)", "this(v4, v1)"),
            plain.replace("this(v1, v4)", "this(v1, v4, c())"),
            plain.replace("this(v1, v4)", "this(v1, v1)"),
            plain.replace("this(v1, v4)", "this(0, v4)"),
            plain.replace("        // line 63\n", "        b();\n"),
        ] {
            assert!(
                f(&other.replace("v1 = 0;", "v1 = a();"))
                    .is_some_and(|(t, _)| t.contains("            v1 = a();\n"))
            );
        }
        // A comment in the `if`; a copy the call reads.
        assert!(
            f(&src.replace(
                "            v1 = 0;",
                "            // line 9\n            v1 = 0;"
            ))
            .is_some_and(|(t, _)| t.contains("? 0 : v1") && !t.contains("line 9"))
        );
        assert_eq!(
            f(&src.replace("        r3 = v3", "        r7 = v1;\n        r3 = v3").replace("this(v1,", "this(r7,")),
            Some((
                "        // line 63\n        this((v2 & 1) != 0 ? 0 : v1, ((v3 & 0x2) != 0 ? null : v4) + 1);\n        return;\n".to_string(),
                vec!["r2".to_string(), "r7".to_string(), "r3".to_string()]
            ))
        );
        // The copy and the parameter both read by the call.
        assert_eq!(
            f(&src
                .replace("        r3 = v3", "        r7 = v1;\n        r3 = v3")
                .replace("this(v1, v4 + 1)", "this(r7, v1)")),
            None
        );
        // A field read or a static set between, a field as another argument, an
        // assignment in the value: it stays.
        for other in [
            plain.replace("        // line 63\n", "        COUNT = 0;\n"),
            plain.replace("        // line 63\n", "        r5 = COUNT;\n"),
            plain.replace("this(v1, v4)", "this(COUNT, v1, v4)"),
            plain.replace("this(v1, v4)", "this($F, v1, v4)"),
            plain.replace("        // line 63\n", "        r5 = $F;\n"),
        ] {
            assert!(
                f(&other.replace("v1 = 0;", "v1 = a();"))
                    .is_some_and(|(t, _)| t.contains("            v1 = a();\n"))
            );
        }
        for x in [
            "a(r9 = 1)",
            "a(v5++)",
            "a(--v5)",
            "a(v5 += 2)",
            "a(v5 <<= 1)",
            "a(v5 >>>= 1)",
            "a(v5 >>= 1)",
        ] {
            assert!(
                f(&plain.replace("v1 = 0;", &format!("v1 = {x};")))
                    .is_some_and(|(t, _)| t.contains(&format!("            v1 = {x};\n")))
            );
        }
        // Comparisons and an escape in the value, a literal with a comma and a parenthesis
        // beside it: read in the call.
        assert!(
            f(&plain
                .replace("v1 = 0;", "v1 = a(v5 <= 2, v5 == 3, \"=,\\\"\");")
                .replace("this(v1, v4)", "this(v1, v4, \"a,b(\")"))
            .is_some_and(|(t, _)| t.contains("? a(v5 <= 2, v5 == 3, \"=,\\\"\") : v1"))
        );
        // The value through a temporary and a cast; the copy further down.
        let cast = plain.replace(
            "            v1 = 0;\n",
            "            r6 = a.B.C;\n            v1 = (a.D) r6;\n",
        );
        assert_eq!(
            f(&cast).map(|(t, g)| (t.contains("? (a.D) a.B.C : v1"), g)),
            Some((
                true,
                vec!["r2".to_string(), "r6".to_string(), "r3".to_string()]
            ))
        );
        assert!(
            f(&cast.replace("(a.D) r6", "r6")).is_some_and(|(t, _)| t.contains("? a.B.C : v1"))
        );
        // A value with an operator: grouped under a cast, a primitive one too.
        assert!(
            f(&cast
                .replace("r6 = a.B.C;", "r6 = v5 / 2;")
                .replace("(a.D) r6", "(double) r6"))
            .is_some_and(|(t, _)| t.contains("? (double) (v5 / 2) : v1"))
        );
        assert!(
            f(&cast.replace("r6 = a.B.C;", "r6 = a.b(v5);"))
                .is_some_and(|(t, _)| t.contains("? (a.D) (a.b(v5)) : v1"))
        );
        assert!(
            f(&cast.replace("r6 = a.B.C;", "r6 = v5 + 1;"))
                .is_some_and(|(t, _)| t.contains("? (a.D) (v5 + 1) : v1"))
        );
        assert!(
            f(&cast
                .replace("r6 = a.B.C;", "r6 = v5 + 1;")
                .replace("(a.D) r6", "r6"))
            .is_some_and(|(t, _)| t.contains("? v5 + 1 : v1"))
        );
        // Read again; a cast that calls; not the value of the parameter.
        assert!(
            f(&cast.replace("        return;\n", "        x(r6);\n"))
                .is_none_or(|(t, _)| t.contains("r6 = a.B.C;"))
        );
        assert!(
            f(&cast.replace("(a.D) r6", "(a.D) f(r6)"))
                .is_none_or(|(t, _)| t.contains("r6 = a.B.C;"))
        );
        assert!(
            f(&cast.replace("(a.D) r6", "5 - r6")).is_none_or(|(t, _)| t.contains("r6 = a.B.C;"))
        );
        assert!(
            f(&cast.replace("(a.D) r6", "(a.D) (a.E) r6"))
                .is_none_or(|(t, _)| t.contains("r6 = a.B.C;"))
        );
        // Through a temporary it computes (a cast): beside an argument that is not plain,
        // it stays.
        assert!(
            f(&src.replace(
                "            v1 = 0;\n",
                "            r6 = 0;\n            v1 = (a.D) r6;\n"
            ))
            .is_some_and(|(t, _)| t.contains("r6 = 0;"))
        );
        let far = plain
            .replace(
                "        // line 63\n",
                "        r0 = this;\n        r7 = v1;\n        // line 63\n",
            )
            .replace("this(v1,", "this(r7,");
        assert_eq!(
            f(&far),
            Some((
                "        r0 = this;\n        // line 63\n        this((v2 & 1) != 0 ? 0 : v1, (v3 & 0x2) != 0 ? null : v4);\n        return;\n".to_string(),
                vec!["r2".to_string(), "r7".to_string(), "r3".to_string()]
            ))
        );
        // A line between reading the copy or the parameter.
        // Before the copy and after it.
        for read in ["x(r7);", "x(v1);"] {
            for at in ["        r0 = this;\n", "        r7 = v1;\n"] {
                let between = far.replace(at, &format!("{at}        {read}\n"));
                assert!(f(&between).is_none_or(|(t, _)| t.contains("v1 = 0;")));
            }
        }
        // A field as the value or the mask: not.
        assert_eq!(
            f(&src.replace("v1 = 0;", "v1 = FLAG;")).map(|(t, _)| t.contains("? FLAG :")),
            Some(false)
        );
        assert_eq!(
            f(&src.replace("r2 = v2 & 1;", "r2 = mask & 1;"))
                .map(|(t, _)| t.contains("(mask & 1)")),
            Some(false)
        );
    }

    #[test]
    fn quiet_constructor_first() {
        let f = |b: &str| quiet_super_first(b, false);
        assert_eq!(
            f("        this.$a = v1;\n        // line 3\n        this.b = 0;\n        super(4, v6);\n        x();\n").as_deref(),
            Some("        super(4, v6);\n        this.$a = v1;\n        // line 3\n        this.b = 0;\n        x();\n")
        );
        // A constructor of the same class: it may set the same field.
        assert_eq!(f("        this.a = v1;\n        this(v2, null);\n"), None);
        // Nothing before; something else before; a value not plain; `this` handed over;
        // nested; two calls.
        assert_eq!(f("        super(1);\n        this.a = v1;\n"), None);
        assert_eq!(
            f("        r0 = v1;\n        this.a = v1;\n        super(r0);\n"),
            None
        );
        assert_eq!(f("        this.a = v1.b;\n        super(1);\n"), None);
        assert_eq!(f("        this.a = v1;\n        super(x());\n"), None);
        assert_eq!(f("        this.a = v1;\n        super(this);\n"), None);
        assert_eq!(
            f("        this.a = v1;\n        if (c) {\n            super(1);\n        }\n"),
            None
        );
        assert_eq!(
            f("        this.a = v1;\n        super(1);\n        super(2);\n"),
            None
        );
        assert_eq!(f("        this.a = v1;\n        super(\"a, b\");\n"), None);
    }

    #[test]
    fn statements_ending_abruptly() {
        let lines = |s: &'static str| s.split_inclusive('\n').collect::<Vec<_>>();
        let ab = |s: &'static str| {
            let l = lines(s);
            ends_abruptly(&l, 0, l.len(), 8, &[])
        };
        assert!(ab("        x();\n        return;\n"));
        assert!(!ab("        x();\n"));
        // A chain ending in an `else`, each branch leaving; started otherwise, not.
        assert!(ab(
            "        if (c) {\n            return;\n        } else {\n            throw x;\n        }\n"
        ));
        assert!(!ab(
            "        synchronized (c) {\n            return;\n        } else {\n            return;\n        }\n"
        ));
        // A label's own `break` leaves only it.
        assert!(!ab(
            "        L0001: {\n            break L0001;\n        }\n"
        ));
        assert!(ab(
            "        L0001: {\n            break L0002;\n        }\n"
        ));
    }

    #[test]
    fn rethrows_wrapped() {
        let checked = |t: &str| t.starts_with("c.");
        let f = |t: &str| rethrow_wrapped(t, &checked);
        let a = "        L0010: {\n            L0020: {\n                monitor_enter(r0);\n                try {\n                    f();\n                    monitor_exit(r0);\n                } catch (java.lang.Throwable e) {\n                    r1 = e;\n                    break L0020;\n                }\n                return;\n            }\n            monitor_exit(r0);\n            try {\n                throw r1;\n            } catch (c.E e) {\n                break L0010;\n            }\n        }\n";
        assert_eq!(f(a), vec!["        L0010: {\n            try {\n                L0020: {\n                    monitor_enter(r0);\n                    try {\n                        f();\n                        monitor_exit(r0);\n                    } catch (java.lang.Throwable e) {\n                        r1 = e;\n                        break L0020;\n                    }\n                    return;\n                }\n                monitor_exit(r0);\n                throw r1;\n            } catch (c.E e) {\n                break L0010;\n            }\n        }\n".to_string()]);
        // An unchecked catch, a call outside a `try` taking them first: none.
        assert!(f(&a.replace("c.E e", "u.R e")).is_empty());
        assert!(
            f(&a.replace(
                "                return;\n",
                "                g();\n                return;\n"
            ))
            .is_empty()
        );
        assert!(f(&a.replace("java.lang.Throwable e", "c.D e")).is_empty());
        // A `try` taking them first: covered.
        assert_eq!(f(&a.replace("java.lang.Throwable e", "c.E e")).len(), 1);
        // A one-line `if` of a jump: its test calling, not; of variables, taken.
        assert!(
            f(&a.replace(
                "                return;\n",
                "                if (r3.x()) break L0010;\n                return;\n"
            ))
            .is_empty()
        );
        assert_eq!(
            f(&a.replace(
                "                return;\n",
                "                if (r3 == null) break L0010;\n                return;\n"
            ))
            .len(),
            1
        );
        // Not after a block taking a lock: none.
        assert!(f(&a.replace("                monitor_enter(r0);\n", "")).is_empty());
        // Last in the loop retrying the release: its catches out of it.
        let l = "        L0010: {\n            monitor_enter(r0);\n            try {\n                f();\n                monitor_exit(r0);\n            } catch (java.lang.Throwable e) {\n                r1 = e;\n                break L0010;\n            }\n            return;\n        }\n        while (true) {\n            try {\n                monitor_exit(r0);\n            } catch (java.lang.Throwable e) {\n                r1 = e;\n                continue;\n            }\n            try {\n                throw r1;\n            } catch (c.E e) {\n                r2 = e;\n                return;\n            }\n        }\n";
        assert_eq!(
            f(l),
            vec!["        try {\n            L0010: {\n                monitor_enter(r0);\n                try {\n                    f();\n                    monitor_exit(r0);\n                } catch (java.lang.Throwable e) {\n                    r1 = e;\n                    break L0010;\n                }\n                return;\n            }\n            while (true) {\n                try {\n                    monitor_exit(r0);\n                } catch (java.lang.Throwable e) {\n                    r1 = e;\n                    continue;\n                }\n                throw r1;\n            }\n        } catch (c.E e) {\n            r2 = e;\n            return;\n        }\n".to_string()]
        );
        // A catch jumping by the loop's label: none (it goes out of it).
        let labeled = l
            .replace("        while (true) {", "        C0001: while (true) {")
            .replace(
                "                r2 = e;\n                return;",
                "                r2 = e;\n                break C0001;",
            );
        assert!(f(&labeled).is_empty());
        // After a `case` label too.
        assert!(f(&labeled.replace("                break C0001;", "                switch (r2) {\n                    case 1: continue C0001;\n                }\n                return;")).is_empty());
        assert_eq!(f(&labeled.replace("break C0001;", "return;")).len(), 1);
        // A catch completing normally, or jumping in the loop: none (it goes out of it).
        assert!(
            f(&l.replace(
                "                r2 = e;\n                return;\n",
                "                r2 = e;\n"
            ))
            .is_empty()
        );
        assert!(
            f(&l.replace(
                "                return;\n            }\n        }",
                "                continue;\n            }\n        }"
            ))
            .is_empty()
        );
    }

    #[test]
    fn rethrows_wrapped_taking() {
        let checked = |t: &str| t.starts_with("c.");
        let f = |t: &str| rethrow_wrapped(t, &checked);
        let a = "        L0010: {\n            try {\n                r0 = this.lock;\n                monitor_enter(r0);\n            } catch (java.lang.Throwable e) {\n                r9 = e;\n                break L0010;\n            }\n            L0020: {\n                try {\n                    f();\n                    monitor_exit(r0);\n                } catch (java.lang.Throwable e) {\n                    r1 = e;\n                    break L0020;\n                }\n                return;\n            }\n            monitor_exit(r0);\n            try {\n                throw r1;\n            } catch (java.lang.Throwable e2) {\n                r9 = e2;\n                break L0010;\n            }\n        }\n";
        assert_eq!(f(a), vec!["        L0010: {\n            try {\n                r0 = this.lock;\n            } catch (java.lang.Throwable e) {\n                r9 = e;\n                break L0010;\n            }\n            try {\n                L0020: {\n                    monitor_enter(r0);\n                    try {\n                        f();\n                        monitor_exit(r0);\n                    } catch (java.lang.Throwable e) {\n                        r1 = e;\n                        break L0020;\n                    }\n                    return;\n                }\n                monitor_exit(r0);\n                throw r1;\n            } catch (java.lang.Throwable e2) {\n                r9 = e2;\n                break L0010;\n            }\n        }\n".to_string()]);
        // Alone in its `try`: that goes.
        let b = a.replace("                r0 = this.lock;\n", "");
        let w = "        L0010: {\n            try {\n                r0 = this.lock;\n            } catch (java.lang.Throwable e) {\n                r9 = e;\n                break L0010;\n            }\n            try {\n                L0020: {\n                    monitor_enter(r0);\n                    try {\n                        f();\n                        monitor_exit(r0);\n                    } catch (java.lang.Throwable e) {\n                        r1 = e;\n                        break L0020;\n                    }\n                    return;\n                }\n                monitor_exit(r0);\n                throw r1;\n            } catch (java.lang.Throwable e2) {\n                r9 = e2;\n                break L0010;\n            }\n        }\n".replace(
            "            try {\n                r0 = this.lock;\n            } catch (java.lang.Throwable e) {\n                r9 = e;\n                break L0010;\n            }\n",
            "",
        );
        assert_eq!(f(&b), vec![w]);
        // Other catches; a line that may throw outside the `try`s (any exception taken).
        assert!(f(&a.replace("                r9 = e2;", "                r8 = e2;")).is_empty());
        assert!(
            f(&a.replace(
                "                return;\n",
                "                r2 = r3.x;\n                return;\n"
            ))
            .is_empty()
        );
        // A catch of the `try` taking it completing normally: none (the rethrow's the
        // same).
        let normal = a.replace(
            "                r9 = e2;\n                break L0010;\n",
            "                r9 = e2;\n",
        );
        assert!(
            f(&normal.replace(
                "                r9 = e;\n                break L0010;\n",
                "                r9 = e;\n"
            ))
            .is_empty()
        );
        // A block between the `try` taking it and the labeled one: none.
        assert!(
            f(&a.replace(
                "            L0020: {\n",
                "            if (z) {\n                r5 = 1;\n            }\n            L0020: {\n"
            ))
            .is_empty()
        );
        // A one-line `if` of a jump, its test of variables: taken; of a call: not.
        assert_eq!(
            f(&a.replace(
                "                return;\n",
                "                if (r3 == null) break L0010;\n                return;\n"
            ))
            .len(),
            1
        );
        assert!(
            f(&a.replace(
                "                return;\n",
                "                if (r3.x()) break L0010;\n                return;\n"
            ))
            .is_empty()
        );
        // One throwing nothing: taken.
        assert_eq!(
            f(&a.replace(
                "                return;\n",
                "                r2 = r3;\n                return;\n"
            ))
            .len(),
            1
        );
    }

    #[test]
    fn try_ending_abruptly() {
        let ends = |t: &str| {
            let lines: Vec<&str> = t.split_inclusive('\n').collect();
            ends_abruptly(&lines, 0, lines.len(), 8, &[])
        };
        let t = "        try {\n            throw r1;\n        } catch (c.E e) {\n            break L0010;\n        } catch (c.F e) {\n            return;\n        }\n";
        assert!(ends(t));
        // A catch, or the statements, completing normally; a `finally`: not.
        assert!(!ends(
            &t.replace("            return;\n", "            r2 = 0;\n")
        ));
        assert!(!ends(
            &t.replace("            throw r1;\n", "            r2 = 0;\n")
        ));
        assert!(!ends(&t.replace("} catch (c.F e) {", "} finally {")));
    }

    #[test]
    fn rethrow_copies() {
        let a = "        r2 = r1;\n        monitor_exit(r0);\n        throw r2;\n";
        let w = "        monitor_exit(r0);\n        throw r1;\n";
        assert_eq!(rethrow_copy(a), Some((w.to_string(), "r2".to_string())));
        let d = a.replace("        r2 = r1;", "        java.lang.Throwable r2 = r1;");
        assert_eq!(rethrow_copy(&d), Some((w.to_string(), "r2".to_string())));
        // Read again, not right before the release, not a release, not thrown: none.
        assert_eq!(rethrow_copy(&format!("{a}        f(r2);\n")), None);
        assert_eq!(
            rethrow_copy(&a.replace("        monitor_exit(r0);", "        r1 = r3;")),
            None
        );
        assert_eq!(
            rethrow_copy(&a.replace("monitor_exit(r0);", "f(r0);")),
            None
        );
        assert_eq!(rethrow_copy(&a.replace("throw r2;", "return;")), None);
        // First in the loop retrying the release.
        let l = "        while (true) {\n            r2 = r1;\n            try {\n                monitor_exit(r0);\n            } catch (java.lang.Throwable e) {\n                r1 = e;\n                continue;\n            }\n            break;\n        }\n        throw r2;\n";
        assert_eq!(
            rethrow_copy(l),
            Some(("        while (true) {\n            try {\n                monitor_exit(r0);\n            } catch (java.lang.Throwable e) {\n                r1 = e;\n                continue;\n            }\n            break;\n        }\n        throw r1;\n".to_string(), "r2".to_string()))
        );
        let labeled = l
            .replace("while (true)", "C: while (true)")
            .replace("continue;", "continue C;")
            .replace("break;", "break C;");
        assert!(rethrow_copy(&labeled).is_some());
        // The catch setting the copy, or more in the loop: none.
        assert_eq!(
            rethrow_copy(&l.replace("                r1 = e;", "                r2 = e;")),
            None
        );
        assert_eq!(
            rethrow_copy(&l.replace("            break;", "            f();\n            break;")),
            None
        );
        assert_eq!(rethrow_copy(&l.replace("continue;", "continue C;")), None);
        assert_eq!(
            rethrow_copy(&l.replace("                r1 = e;", "                r3 = e;")),
            None
        );
        assert_eq!(
            rethrow_copy(&l.replace("            break;", "            return;")),
            None
        );
    }

    #[test]
    fn redundant_tries() {
        let a = "        try {\n            f();\n            try {\n                g();\n            } catch (java.lang.Throwable e) {\n                r1 = e;\n                break L0010;\n            }\n            return;\n        } catch (java.lang.Throwable e2) {\n            r1 = e2;\n            break L0010;\n        }\n";
        assert_eq!(
            redundant_try(a).as_deref(),
            Some(
                "        try {\n            f();\n            g();\n            return;\n        } catch (java.lang.Throwable e2) {\n            r1 = e2;\n            break L0010;\n        }\n"
            )
        );
        // Both completing normally: none (the inner one's goes on in the other).
        assert_eq!(
            redundant_try(
                &a.replace("                break L0010;\n", "")
                    .replace("            break L0010;\n", "")
            ),
            None
        );
        // Not right in the other's statements (an `if` between): none.
        assert_eq!(
            redundant_try(
                "        try {\n            f();\n            if (x) {\n                try {\n                    g();\n                } catch (java.lang.Throwable e) {\n                    r1 = e;\n                    break L0010;\n                }\n            }\n            return;\n        } catch (java.lang.Throwable e2) {\n            r1 = e2;\n            break L0010;\n        }\n"
            ),
            None
        );
        // Other catches, one calling, one completing normally: none.
        assert_eq!(
            redundant_try(&a.replace("                r1 = e;", "                r2 = e;")),
            None
        );
        assert_eq!(
            redundant_try(&a.replace("                r1 = e;", "                r1 = h(e);")),
            None
        );
        assert_eq!(
            redundant_try(&a.replace(
                "                break L0010;\n            }\n            return;",
                "            }\n            return;"
            )),
            None
        );
    }

    #[test]
    fn enter_after_tries() {
        let f = |t: &str| enter_after_try(t, &|c: &str| c.starts_with("android."));
        let a = "        try {\n            r0 = this.lock;\n            monitor_enter(r0);\n        } catch (android.os.RemoteException e) {\n            break L0010;\n        }\n        L0020: {\n            r1 = 1;\n        }\n";
        assert_eq!(
            f(a).as_deref(),
            Some(
                "        try {\n            r0 = this.lock;\n        } catch (android.os.RemoteException e) {\n            break L0010;\n        }\n        L0020: {\n            monitor_enter(r0);\n            r1 = 1;\n        }\n"
            )
        );
        // No labeled block after: right after the `try`.
        let b = a.replace(
            "        L0020: {\n            r1 = 1;\n        }\n",
            "        r1 = 1;\n",
        );
        assert_eq!(
            f(&b).as_deref(),
            Some(
                "        try {\n            r0 = this.lock;\n        } catch (android.os.RemoteException e) {\n            break L0010;\n        }\n        monitor_enter(r0);\n        r1 = 1;\n"
            )
        );
        // A catch that may take it, one completing normally, not last: none.
        assert_eq!(
            f(&a.replace("android.os.RemoteException", "java.lang.Exception")),
            None
        );
        // Several types in one, an unchecked one: none.
        assert_eq!(
            f(&a.replace(
                "android.os.RemoteException e",
                "android.os.RemoteException | android.os.X e"
            )),
            None
        );
        assert_eq!(
            f(&a.replace(
                "android.os.RemoteException",
                "java.lang.IllegalStateException"
            )),
            None
        );
        assert_eq!(
            f(&a.replace("            break L0010;\n", "            r2 = 0;\n")),
            None
        );
        assert_eq!(
            f(&a.replace(
                "            monitor_enter(r0);\n",
                "            monitor_enter(r0);\n            r2 = 0;\n"
            )),
            None
        );
        // Two catches, the second may take it: none.
        assert_eq!(
            f(&a.replace(
                "            break L0010;\n        }\n",
                "            break L0010;\n        } catch (java.lang.Throwable e) {\n            throw e;\n        }\n"
            )),
            None
        );
    }

    #[test]
    fn synchronized_blocks() {
        let f = synchronized_block;
        // The block ending in a `throw` a catch leaving it wraps: thrown in the block.
        let z = "        L0010: {\n            monitor_enter(this);\n            try {\n                r0 = this.ok();\n            } catch (java.lang.Throwable e) {\n                r2 = e;\n                break L0010;\n            }\n            if (r0 == false) {\n                try {\n                    this.put();\n                } catch (java.lang.Throwable e) {\n                    r2 = e;\n                    break L0010;\n                }\n                monitor_exit(this);\n                return;\n            }\n            try {\n                r1 = \"m\";\n            } catch (java.lang.Throwable e) {\n                r2 = e;\n                break L0010;\n            }\n            try {\n                r3 = new X(r1);\n                throw r3;\n            } catch (java.lang.Throwable e) {\n                r2 = e;\n                break L0010;\n            }\n        }\n        monitor_exit(this);\n        throw r2;\n";
        let want = "        synchronized (this) {\n            r0 = this.ok();\n            if (r0 == false) {\n                this.put();\n                return;\n            }\n            r1 = \"m\";\n            r3 = new X(r1);\n            throw r3;\n        }\n";
        assert_eq!(f(z), Some((want.to_string(), "r2".to_string())));
        // Ending in a statement it wraps that completes normally: none.
        assert_eq!(f(&z.replace("                throw r3;\n", "")), None);
        // Ending in a try with another catch before the one leaving the block (it stays,
        // and may complete normally): none.
        assert_eq!(
            f(&z.replace(
                "                throw r3;\n            } catch (java.lang.Throwable e) {",
                "                throw r3;\n            } catch (java.lang.RuntimeException e) {\n                r4 = e;\n            } catch (java.lang.Throwable e) {"
            )),
            None
        );
        // Released inside a catch's statements, then statements without the lock.
        let a = "        L0016: {\n            r0_1 = r0.lock;\n            monitor_enter(r0_1);\n            try {\n                r1 = a();\n                monitor_exit(r0_1);\n            } catch (java.lang.Throwable e) {\n                r1_2 = e;\n                break L0016;\n            }\n            b(r1);\n            return;\n        }\n        C0016: while (true) {\n            try {\n                monitor_exit(r0_1);\n            } catch (java.lang.Throwable e) {\n                r1_2 = e;\n                continue C0016;\n            }\n            break C0016;\n        }\n        throw r1_2;\n";
        let want = "        r0_1 = r0.lock;\n        synchronized (r0_1) {\n            r1 = a();\n        }\n        b(r1);\n        return;\n";
        assert_eq!(f(a), Some((want.to_string(), "r1_2".to_string())));
        // An early release followed by a return; the plain release form.
        let c = "        L0010: {\n            monitor_enter(this);\n            try {\n                r0 = this.ok();\n            } catch (java.lang.Throwable e) {\n                r2 = e;\n                break L0010;\n            }\n            if (r0 == false) {\n                monitor_exit(this);\n                return null;\n            }\n            try {\n                r1 = this.get();\n            } catch (java.lang.Throwable e) {\n                r2 = e;\n                break L0010;\n            }\n            monitor_exit(this);\n            return r1;\n        }\n        monitor_exit(this);\n        throw r2;\n";
        let want = "        synchronized (this) {\n            r0 = this.ok();\n            if (r0 == false) {\n                return null;\n            }\n            r1 = this.get();\n        }\n        return r1;\n";
        assert_eq!(f(c), Some((want.to_string(), "r2".to_string())));
        // An early release followed by a call; the lock set in the body; another catch
        // in a wrapped try; the exception read elsewhere; a release of another lock.
        assert_eq!(
            f(&c.replace(
                "                return null;\n",
                "                return x();\n"
            )),
            None
        );
        assert_eq!(
            f(&c.replace(
                "                r1 = this.get();\n",
                "                r1 = this.get();\n                this = r1;\n"
            )),
            None
        );
        assert_eq!(
            f(&a.replace(
                "monitor_enter(r0_1);",
                "monitor_enter(r0_1);\n            r0_1 = v1;"
            )),
            None
        );
        assert!(
            f(&c.replace("            } catch (java.lang.Throwable e) {\n                r2 = e;\n                break L0010;\n            }\n            if", "            } catch (t.X e2) {\n                monitor_exit(this);\n                return null;\n            } catch (java.lang.Throwable e) {\n                r2 = e;\n                break L0010;\n            }\n            if")).is_some()
        );
        assert_eq!(
            f(&c.replace(
                "            return r1;\n",
                "            r2.x();\n            return r1;\n"
            )),
            None
        );
        assert_eq!(
            f(&c.replace(
                "                monitor_exit(this);\n                return null;",
                "                monitor_exit(v1);\n                return null;"
            )),
            None
        );
        // An early release followed by statements of one line, then leaving: they stay in
        // the block; one opening a block, or jumping, between: not.
        let after = c.replace(
            "                monitor_exit(this);\n                return null;",
            "                monitor_exit(this);\n                // line 9\n                b(r0);\n                return null;",
        );
        let want = "        synchronized (this) {\n            r0 = this.ok();\n            if (r0 == false) {\n                // line 9\n                b(r0);\n                return null;\n            }\n            r1 = this.get();\n        }\n        return r1;\n";
        assert_eq!(f(&after), Some((want.to_string(), "r2".to_string())));
        for between in [
            "if (r0) {\n                }",
            "monitor_exit(this);",
            "throw r2;",
            "for (;;) b();",
            "if (r0) return;",
            "C2: x();",
            "do b(); while (r0);",
            "this.notify();",
            "r1.wait(5L);",
            "x = java.lang.Thread.holdsLock(this);",
            "r1 = new t.A() {\n                    void f() {\n                    }\n                };",
        ] {
            let b = c.replace(
                "                monitor_exit(this);\n                return null;",
                &format!("                monitor_exit(this);\n                {between}\n                return null;"),
            );
            assert_eq!(f(&b), None, "{between}");
        }
        // Statements before a release without one after: leaving holds the lock.
        assert_eq!(
            f(&c.replace(
                "                monitor_exit(this);\n                return null;",
                "                b(r0);\n                return null;",
            )),
            None
        );
        // A release followed by statements a catch leaving the block wraps (the catch
        // would release again): not.
        let wrapped = c.replace(
            "                monitor_exit(this);\n                return null;",
            "                monitor_exit(this);\n                try {\n                    b(r0);\n                } catch (java.lang.Throwable e) {\n                    r2 = e;\n                    break L0010;\n                }\n                return null;",
        );
        assert_eq!(f(&wrapped), None);
        // The release retried in a loop throwing in it.
        let looped = c.replace(
            "        monitor_exit(this);\n        throw r2;\n",
            "        while (true) {\n            try {\n                monitor_exit(this);\n            } catch (java.lang.Throwable e) {\n                r2 = e;\n                continue;\n            }\n            throw r2;\n        }\n",
        );
        let want_c = "        synchronized (this) {\n            r0 = this.ok();\n            if (r0 == false) {\n                return null;\n            }\n            r1 = this.get();\n        }\n        return r1;\n";
        assert_eq!(f(&looped), Some((want_c.to_string(), "r2".to_string())));
        let labeled = looped
            .replace("        while (true) {", "        C1: while (true) {")
            .replace("                continue;", "                continue C1;");
        assert_eq!(f(&labeled), Some((want_c.to_string(), "r2".to_string())));
        for bad in [
            ("                continue;", "                break;"),
            (
                "            throw r2;\n        }",
                "            throw r1;\n        }",
            ),
            (
                "                r2 = e;\n                continue;",
                "                r3 = e;\n                continue;",
            ),
            (
                "\n            }\n            throw r2;",
                "\n            } finally {\n            }\n            throw r2;",
            ),
            (
                "            } catch (java.lang.Throwable e) {\n                r2 = e;\n                continue;",
                "            } catch (t.X e) {\n                r2 = e;\n                continue;",
            ),
            (
                "            try {\n                monitor_exit(this);\n            } catch (java.lang.Throwable e) {\n                r2 = e;\n                continue;",
                "            if (r0) {\n                monitor_exit(this);\n            } catch (java.lang.Throwable e) {\n                r2 = e;\n                continue;",
            ),
            (
                "                continue;\n            }\n            throw r2;",
                "                continue;\n            } catch (t.Y e2) {\n            throw r2;",
            ),
        ] {
            assert_eq!(f(&looped.replace(bad.0, bad.1)), None, "{bad:?}");
        }
        // A catch after others: only it goes.
        let multi = a
            .replace(
                "            } catch (java.lang.Throwable e) {\n                r1_2 = e;\n                break L0016;\n            }\n            b(r1);",
                "            } catch (t.X e2) {\n                r1 = null;\n            } catch (java.lang.Throwable e) {\n                r1_2 = e;\n                break L0016;\n            }\n            b(r1);",
            )
            .replace(
                "                monitor_exit(r0_1);\n            } catch (t.X",
                "            } catch (t.X",
            )
            .replace(
                "            b(r1);",
                "            monitor_exit(r0_1);\n            b(r1);",
            );
        let (b, _) = f(&multi).unwrap_or_default();
        assert!(
            b.contains(
                "        synchronized (r0_1) {\n            try {\n                r1 = a();\n            } catch (t.X e2) {\n                r1 = null;\n            }\n        }\n        b(r1);\n"
            ),
            "{b}"
        );
        // Statements after the last release still in a catch: not.
        assert_eq!(
            f(&a.replace(
                "                monitor_exit(r0_1);\n",
                "                monitor_exit(r0_1);\n                c();\n"
            )),
            None
        );
        // Released only in branches, each then leaving: the block holds the whole body.
        let branches = "        L0010: {\n            monitor_enter(this);\n            try {\n                r0 = this.ok();\n            } catch (java.lang.Throwable e) {\n                r2 = e;\n                break L0010;\n            }\n            if (r0 == false) {\n                monitor_exit(this);\n                return null;\n            } else {\n                monitor_exit(this);\n                return r0;\n            }\n        }\n        monitor_exit(this);\n        throw r2;\n";
        let want = "        synchronized (this) {\n            r0 = this.ok();\n            if (r0 == false) {\n                return null;\n            } else {\n                return r0;\n            }\n        }\n";
        assert_eq!(f(branches), Some((want.to_string(), "r2".to_string())));
        // Leaving without releasing: not.
        assert_eq!(
            f(&branches.replacen(
                "                monitor_exit(this);\n                return null;",
                "                return null;",
                1
            )),
            None
        );
        assert_eq!(
            f(&c.replace(
                "            if (r0 == false) {\n                monitor_exit(this);\n",
                "            if (r0 == false) {\n"
            )),
            None
        );
        // Not followed by the release and the throw; a catch after the last release; a
        // release of another lock; the block completing normally.
        assert_eq!(
            f(&c.replace(
                "        monitor_exit(this);\n        throw r2;\n",
                "        throw r2;\n"
            )),
            None
        );
        assert_eq!(
            f(&a.replace(
                "            b(r1);\n",
                "            try {\n                b(r1);\n            } catch (java.lang.Throwable e) {\n                r1_2 = e;\n                break L0016;\n            }\n"
            )),
            None
        );
        assert_eq!(
            f(&c.replace(
                "                r1 = this.get();\n",
                "                r1 = this.get();\n                monitor_exit(v9);\n"
            )),
            None
        );
        assert_eq!(
            f(&a.replace(
                "            b(r1);\n            return;\n",
                "            b(r1);\n"
            )),
            None
        );
        // A throw in another catch's statements without a release; a one-line jump out;
        // an unlabeled `break` with no loop in the body; an early release followed by a
        // jump to a label in the body.
        let other = c.replace(
            "            } catch (java.lang.Throwable e) {\n                r2 = e;\n                break L0010;\n            }\n            if",
            "            } catch (t.X e2) {\n                throw e2;\n            } catch (java.lang.Throwable e) {\n                r2 = e;\n                break L0010;\n            }\n            if",
        );
        assert_eq!(f(&other), None);
        assert!(
            f(&other.replace(
                "                throw e2;",
                "                monitor_exit(this);\n                throw e2;"
            ))
            .is_some()
        );
        assert_eq!(
            f(&c.replace(
                "                r1 = this.get();\n",
                "                r1 = this.get();\n                if (r1 == null) break L0099;\n"
            )),
            None
        );
        assert_eq!(
            f(&c.replace(
                "                monitor_exit(this);\n                return null;",
                "                monitor_exit(this);\n                break;"
            )),
            None
        );
        assert_eq!(
            f(&c.replace("            if (r0 == false) {\n                monitor_exit(this);\n                return null;\n            }\n", "            L0020: {\n                if (r0 == false) {\n                    monitor_exit(this);\n                    break L0020;\n                }\n            }\n")),
            None
        );
        // A one-line `case` jumping out, not released.
        assert_eq!(f(&c.replace("                r1 = this.get();\n", "                r1 = this.get();\n                switch (r1.k) {\n                    case 3: break L0099;\n                }\n")), None);
        // An unlabeled `break` of a labeled loop in the body: it stays in.
        assert!(f(&c.replace("                r1 = this.get();\n", "                r1 = this.get();\n                L0050: for (;;) {\n                    break;\n                }\n")).is_some());
        // An unlabeled `break` out of a loop around the block, not released.
        assert_eq!(f(&c.replace("                r1 = this.get();\n", "                r1 = this.get();\n                if (r1 == null) {\n                    break;\n                }\n")), None);
        // Released again after its last release, then leaving.
        assert_eq!(
            f(&a.replace(
                "            b(r1);\n",
                "            if (c) {\n                monitor_exit(r0_1);\n                return;\n            }\n            b(r1);\n"
            )),
            None
        );
        // Released twice; never released right in the body.
        assert_eq!(
            f(&a.replace("            b(r1);", "            monitor_exit(r0_1);")),
            None
        );
        assert_eq!(
            f(&a.replace("                monitor_exit(r0_1);\n", "")),
            None
        );
    }

    #[test]
    fn rethrow_in_catch_cases() {
        let f = rethrow_in_catch;
        let src = "        L001c: {\n            try {\n                r1 = a();\n            } catch (java.lang.Throwable e) {\n                r4_1 = e;\n                break L001c;\n            }\n            // line 197\n            r0.recycle();\n            return;\n        }\n        r0.recycle();\n        // line 198\n        throw r4_1;\n";
        let want = "        L001c: {\n            try {\n                r1 = a();\n            } catch (java.lang.Throwable e) {\n                r0.recycle();\n                // line 198\n                throw e;\n            }\n            // line 197\n            r0.recycle();\n            return;\n        }\n";
        assert_eq!(f(src), Some((want.to_string(), "r4_1".to_string())));
        // The block may end normally; the variable read again; the caught name in the
        // statements moved; another `break` of the label; not ending in its throw.
        assert_eq!(f(&src.replace("            return;\n", "")), None);
        // Two catches leaving it: the statements in each.
        let two = "        L001c: {\n            try {\n                a();\n            } catch (java.lang.Throwable e) {\n                r4_1 = e;\n                break L001c;\n            }\n            try {\n                b();\n            } catch (java.lang.Throwable e) {\n                r4_1 = e;\n                break L001c;\n            }\n            return;\n        }\n        r0.recycle();\n        throw r4_1;\n";
        assert_eq!(
            f(two),
            Some((
                "        L001c: {\n            try {\n                a();\n            } catch (java.lang.Throwable e) {\n                r0.recycle();\n                throw e;\n            }\n            try {\n                b();\n            } catch (java.lang.Throwable e) {\n                r0.recycle();\n                throw e;\n            }\n            return;\n        }\n".to_string(),
                "r4_1".to_string()
            ))
        );
        // Another variable in one of them; one a one-line jump.
        assert_eq!(f(&two.replacen("r4_1 = e;", "r4_2 = e;", 1)), None);
        // The same, its variable read once more so the count fits.
        assert_eq!(
            f(&two.replacen("r4_1 = e;", "r4_2 = e;", 1).replace(
                "            return;\n",
                "            c(r4_1);\n            return;\n"
            )),
            None
        );
        assert_eq!(
            f(&two.replacen(
                "            return;\n",
                "            if (c) break L001c;\n            return;\n",
                1
            )),
            None
        );
        // Inside another try in the block: not; a bare `break` moved: not.
        let wrapped = "        L001c: {\n            try {\n                try {\n                    r1 = a();\n                } catch (java.lang.Throwable e) {\n                    r4_1 = e;\n                    break L001c;\n                }\n            } catch (t.X e2) {\n                return;\n            }\n            r0.recycle();\n            return;\n        }\n        r0.recycle();\n        throw r4_1;\n";
        // Inside a synchronized block in the block: not.
        let locked = wrapped
            .replace(
                "            try {\n                try {",
                "            synchronized (v1) {\n                try {",
            )
            .replace(
                "            } catch (t.X e2) {\n                return;\n            }",
                "            }",
            );
        assert_eq!(f(&locked), None);
        assert!(
            f(&wrapped
                .replace(
                    "            try {\n                try {",
                    "            if (c) {\n                try {"
                )
                .replace(
                    "            } catch (t.X e2) {\n                return;\n            }",
                    "            }"
                ))
            .is_some()
        );
        assert_eq!(f(wrapped), None);
        assert_eq!(
            f(&src.replace(
                "r0.recycle();\n        // line 198",
                "if (c) break;\n        // line 198"
            )),
            None
        );
        // An `if` whose branches all leave, a loop never left: it cannot complete normally.
        let branches = src.replace(
            "            return;\n        }\n        r0.recycle();",
            "            if (c) {\n                return;\n            } else if (d) {\n                throw x;\n            } else {\n                return;\n            }\n        }\n        r0.recycle();",
        );
        assert!(f(&branches).is_some());
        assert_eq!(
            f(&branches.replace(
                "            } else {\n                return;\n            }\n",
                "            }\n"
            )),
            None
        );
        assert_eq!(
            f(&branches.replace("                throw x;\n", "                x();\n")),
            None
        );
        let looped = src.replace(
            "            return;\n        }\n        r0.recycle();",
            "            C0001: while (true) {\n                x();\n            }\n        }\n        r0.recycle();",
        );
        assert!(f(&looped).is_some());
        assert_eq!(
            f(&looped.replace(
                "                x();\n",
                "                if (c) break C0001;\n"
            )),
            None
        );
        // Leaving for another label ends it too; for its own, not.
        assert!(f(&src.replace("            return;\n", "            break L0031;\n")).is_some());
        assert_eq!(
            f(&src.replace("            return;\n", "            break L001c;\n")),
            None
        );
        assert_eq!(
            f(&src.replace(
                "r0.recycle();\n        // line 198",
                "r4_1.x();\n        // line 198"
            )),
            None
        );
        assert_eq!(
            f(&src.replace(
                "r0.recycle();\n        // line 198",
                "e();\n        // line 198"
            )),
            None
        );
        assert_eq!(f(&src.replace("r1 = a();", "if (c) break L001c;")), None);
        assert_eq!(f(&src.replace("throw r4_1;", "throw r4;")), None);
        // Inside an enclosing block: its statements to its end.
        let nested = format!(
            "        if (c) {{\n{}        }}\n        x();\n",
            src.lines()
                .map(|l| format!("    {l}\n"))
                .collect::<String>()
        );
        let (b, _) = rethrow_in_catch(&nested).unwrap_or_default();
        assert!(b.contains("                    r0.recycle();\n                    // line 198\n                    throw e;\n"));
        assert!(b.ends_with("            }\n        }\n        x();\n"));
    }

    #[test]
    fn a_last_return_goes() {
        let ret = |s: &str| without_last_return(s.to_string());
        assert_eq!(ret("        x();\n        return;\n"), "        x();\n");
        // Comments after it stay.
        assert_eq!(
            ret("        return;\n        // end local v1\n\n"),
            "        // end local v1\n\n"
        );
        // Not last, or not right in the body: it stays.
        let mid = "        return;\n        x();\n";
        assert_eq!(ret(mid), mid);
        let inner = "        if (a) {\n            return;\n        }\n";
        assert_eq!(ret(inner), inner);
        let value = "        return r0;\n";
        assert_eq!(ret(value), value);
    }

    #[test]
    fn a_loop_left_by_its_first_test_tests_it_itself() {
        let g = guards();
        let code = "C: while (true) {\n    // line 1\n    if (a == 0) break L;\n    x();\n    if (b == 0) break L;\n    continue C;\n}\n";
        let want = "// line 1\nC: while (a != 0) {\n    x();\n    if (b == 0) break C;\n}\n";
        assert_eq!(
            rewhile(code, "C", "", Some(("break L;", Some(&g)))).as_deref(),
            Some(want)
        );
        // Nothing names it any more: no label.
        let code = "C: while (true) {\n    if (a == 0) break L;\n    x();\n    continue C;\n}\n";
        assert_eq!(
            rewhile(code, "C", "", Some(("break L;", Some(&g)))).as_deref(),
            Some("while (a != 0) {\n    x();\n}\n")
        );
        // A statement before the test: it stays where it is.
        let code = "C: while (true) {\n    x();\n    if (a == 0) break L;\n    continue C;\n}\n";
        assert_eq!(
            rewhile(code, "C", "", Some(("break L;", Some(&g)))).as_deref(),
            Some("C: while (true) {\n    x();\n    if (a == 0) break C;\n}\n")
        );
        // Text in a literal names nothing: no label.
        let code = "C: while (true) {\n    x(\"continue C;\");\n    continue C;\n}\n";
        assert_eq!(
            rewhile(code, "C", "", None).as_deref(),
            Some("while (true) {\n    x(\"continue C;\");\n}\n")
        );
        // A `continue` not last stays, with the label.
        let code = "C: while (true) {\n    if (a == 0) continue C;\n    x();\n}\n";
        assert_eq!(rewhile(code, "C", "", None).as_deref(), Some(code));
        // Not a loop's text.
        assert_eq!(rewhile("x();\n", "C", "", None), None);
    }

    /// [`super::unguard`]'s text.
    fn unguard(
        code: &str,
        guards: &std::collections::HashMap<String, String>,
        brk: &str,
        ind: &str,
    ) -> Option<String> {
        super::unguard(code, guards, brk, ind).map(|(text, _)| text)
    }

    #[test]
    fn unguarded_lines_moved() {
        let code = "    x();\n    if (a == 0) break L;\n    C1: while (true) {\n    }\n";
        let (text, lines) = super::unguard(code, &guards(), "break L;", "    ").unwrap();
        // Each line kept where it starts before and now; the test's line not one.
        let c1 = code.find("    C1").unwrap();
        assert_eq!(lines.first(), Some(&(0, 0)));
        let now = text.find("        C1").unwrap();
        assert!(lines.contains(&(c1, now)));
        let test = code.find("    if").unwrap();
        assert!(lines.iter().all(|&(old, _)| old != test));
        // A loop there recorded where it is now.
        let loops = std::collections::HashMap::from([(1, 10 + c1), (2, 10 + test)]);
        assert_eq!(super::moved_loops(&loops, 10, &lines, 10), [(1, 10 + now)]);
        // Lines after the last test that go (nothing but blanks): none kept.
        let code = "    x();\n    if (a == 0) break L;\n\n";
        let (_, lines) = super::unguard(code, &guards(), "break L;", "    ").unwrap();
        assert_eq!(lines, [(0, 0)]);
    }

    fn guards() -> std::collections::HashMap<String, String> {
        [
            ("if (a == 0)", "if (a != 0)"),
            ("if (b == 0)", "if (b != 0)"),
        ]
        .into_iter()
        .map(|(t, o)| (t.to_string(), o.to_string()))
        .collect()
    }

    #[test]
    fn tests_breaking_out_become_ifs_around_the_rest() {
        let ind = "    ";
        let code = "    x();\n    if (a == 0) break L0004;\n    y();\n\n    if (b == 0) break L0004;\n    return;\n";
        let want = "    x();\n    if (a != 0) {\n        y();\n\n        if (b != 0) {\n            return;\n        }\n    }\n";
        assert_eq!(
            unguard(code, &guards(), "break L0004;", ind).as_deref(),
            Some(want)
        );
    }

    #[test]
    fn tests_with_nothing_after_them_go() {
        let ind = "    ";
        let brk = "break L0004;";
        let code =
            "    x();\n    if (a == 0) break L0004;\n    y();\n    if (b == 0) break L0004;\n\n";
        let want = "    x();\n    if (a != 0) {\n        y();\n    }\n";
        assert_eq!(unguard(code, &guards(), brk, ind).as_deref(), Some(want));
        // Both last: nothing left of them.
        let code = "    x();\n    if (a == 0) break L0004;\n    if (b == 0) break L0004;\n";
        assert_eq!(
            unguard(code, &guards(), brk, ind).as_deref(),
            Some("    x();\n")
        );
    }

    #[test]
    fn any_other_break_keeps_the_block() {
        let ind = "    ";
        let brk = "break L0004;";
        // Deeper in: not right in the block.
        let deeper = "    if (a == 0) break L0004;\n    while (true) {\n        if (b == 0) break L0004;\n    }\n";
        assert_eq!(unguard(deeper, &guards(), brk, ind), None);
        // A test not recorded as one.
        let other = "    if (c == 0) break L0004;\n    y();\n";
        assert_eq!(unguard(other, &guards(), brk, ind), None);
        // No test at all.
        assert_eq!(unguard("    y();\n", &guards(), brk, ind), None);
    }

    #[test]
    fn debug_local_ranges() {
        use crate::dex::debug::Event;
        let start = |reg, name| Event::StartLocal {
            reg,
            name: Some(name),
            ty: None,
            signature: None,
        };
        // Names by index: 0 "a", 1 "b", 2 not a Java name.
        let local = |n: Option<u32>, _: Option<u32>| {
            let name = n.and_then(|i| ["a", "b", "x-y"].get(i as usize).map(|s| s.to_string()));
            (name, None)
        };
        let events = [
            (2, start(1, 0)),
            (5, Event::EndLocal(1)),
            (6, start(1, 2)),
            (8, Event::RestartLocal(1)),
            (9, start(2, 1)),
            (9, Event::EndLocal(2)),
            (10, start(3, 1)),
            (12, start(3, 0)),
        ];
        let got: Vec<(u32, u32, u32, String)> = debug_locals(&events, &local)
            .into_iter()
            .map(|l| (l.reg, l.start, l.end, l.name))
            .collect();
        assert_eq!(
            got,
            [
                // Its end's unit is past it.
                (1, 2, 4, "a".to_string()),
                // The last local started in v1 had no valid name: nothing comes back.
                // Ending where it starts: covers nothing.
                (2, u32::MAX, 0, "b".to_string()),
                // Ended by the next local started in its register.
                (3, 10, 11, "b".to_string()),
                (3, 12, u32::MAX, "a".to_string()),
            ]
        );
        // A restart brings back the last valid local of the register.
        let events = [
            (2, start(1, 0)),
            (4, Event::EndLocal(1)),
            (7, Event::RestartLocal(1)),
        ];
        let got: Vec<(u32, u32)> = debug_locals(&events, &local)
            .into_iter()
            .map(|l| (l.start, l.end))
            .collect();
        assert_eq!(got, [(2, 3), (7, u32::MAX)]);
        // A restart while its local is open ends that one first.
        let events = [(2, start(1, 0)), (5, Event::RestartLocal(1))];
        let got: Vec<(u32, u32)> = debug_locals(&events, &local)
            .into_iter()
            .map(|l| (l.start, l.end))
            .collect();
        assert_eq!(got, [(2, 4), (5, u32::MAX)]);
        // A wide local ends where its upper register takes another, and a wide one
        // started ends the local of the register above.
        let typed = |n: Option<u32>, t: Option<u32>| {
            (
                n.and_then(|i| ["a", "b"].get(i as usize).map(|s| s.to_string())),
                t.map(|i| if i == 0 { "long" } else { "int" }.to_string()),
            )
        };
        let start_t = |reg, name, ty| Event::StartLocal {
            reg,
            name: Some(name),
            ty: Some(ty),
            signature: None,
        };
        let events = [(2, start_t(1, 0, 0)), (6, start_t(2, 1, 1))];
        let got: Vec<(u32, u32, u32)> = debug_locals(&events, &typed)
            .into_iter()
            .map(|l| (l.reg, l.start, l.end))
            .collect();
        assert_eq!(got, [(1, 2, 5), (2, 6, u32::MAX)]);
        let events = [(2, start_t(2, 1, 1)), (6, start_t(1, 0, 0))];
        let got: Vec<(u32, u32, u32)> = debug_locals(&events, &typed)
            .into_iter()
            .map(|l| (l.reg, l.start, l.end))
            .collect();
        assert_eq!(got, [(2, 2, 5), (1, 6, u32::MAX)]);
        // A restarted wide local ends the one above; a restart above ends the wide one.
        let events = [
            (2, start_t(1, 0, 0)),
            (4, Event::EndLocal(1)),
            (5, start_t(2, 1, 1)),
            (7, Event::RestartLocal(1)),
            (9, Event::RestartLocal(2)),
        ];
        let got: Vec<(u32, u32, u32)> = debug_locals(&events, &typed)
            .into_iter()
            .map(|l| (l.reg, l.start, l.end))
            .collect();
        assert_eq!(got, [(1, 2, 3), (2, 5, 6), (1, 7, 8), (2, 9, u32::MAX)]);
    }

    #[test]
    fn folded_tests() {
        // A boolean against a constant: the boolean.
        assert_eq!(bool_test("x != false").as_deref(), Some("x"));
        assert_eq!(bool_test("(a & b) == true").as_deref(), Some("a & b"));
        assert_eq!(bool_test("(a & b) == false").as_deref(), Some("!(a & b)"));
        assert_eq!(bool_test("f() != true").as_deref(), Some("!f()"));
        assert_eq!(bool_test("p == q != false").as_deref(), Some("p == q"));
        assert_eq!(bool_test("p == q == false").as_deref(), Some("p != q"));
        assert_eq!(bool_test("(p == q) == false").as_deref(), Some("p != q"));
        assert_eq!(bool_test("((p == q)) == false").as_deref(), Some("p != q"));
        assert_eq!(
            bool_test("(a ? b : c) == false").as_deref(),
            Some("!(a ? b : c)")
        );
        assert_eq!(bool_test("(x = y) == false").as_deref(), Some("!(x = y)"));
        // Not all the left operand, or no constant.
        assert_eq!(bool_test("a & b != false"), None);
        assert_eq!(bool_test("a && b == true"), None);
        assert_eq!(bool_test("x != 0"), None);
        let f = |t: &str| fold_booleans(t);
        assert_eq!(f("        if (x != false) {\n"), "        if (x) {\n");
        assert_eq!(
            f("        } else if (x == false) {\n"),
            "        } else if (!x) {\n"
        );
        assert_eq!(f("        while (x == true) {\n"), "        while (x) {\n");
        // Nested tests, nothing else: one.
        let nested = |a: &str, b: &str, mid: &str, after: &str| {
            format!(
                "        if ({a}) {{\n            if ({b}) {{\n                g();\n{mid}            }}\n        }}\n{after}"
            )
        };
        assert_eq!(
            f(&nested("i >= 0", "i < a.length", "", "")),
            "        if (i >= 0 && i < a.length) {\n            g();\n        }\n"
        );
        assert_eq!(
            f(&nested("a || b", "c ? d : e", "", "        h();\n")),
            "        if ((a || b) && (c ? d : e)) {\n            g();\n        }\n        h();\n"
        );
        // A test against a constant in either: the boolean.
        assert_eq!(
            f(&nested("i >= 0", "z == true", "", "")),
            "        if (i >= 0 && z) {\n            g();\n        }\n"
        );
        assert_eq!(
            f(&nested("y != false", "z == false", "", "")),
            "        if (y && !z) {\n            g();\n        }\n"
        );
        // So in a boolean chosen by a test.
        let chosen = "        L0: {\n            if (x == true) {\n                z = false;\n                break L0;\n            }\n            z = true;\n        }\n";
        assert_eq!(f(chosen), "        z = !x;\n");
        // Three deep: all one.
        let three = "        if (a) {\n            if (b) {\n                if (c) {\n                    g();\n                }\n            }\n        }\n";
        assert_eq!(
            f(three),
            "        if (a && b && c) {\n            g();\n        }\n"
        );
        // An `else` (to either), or more in the first: kept.
        for t in [
            nested("a", "b", "            } else {\n                h();\n", ""),
            "        if (a) {\n            if (b) {\n                g();\n            }\n        } else {\n            h();\n        }\n".to_string(),
            "        if (a) {\n            if (b) {\n                g();\n            }\n            h();\n        }\n".to_string(),
            "        if (a) {\n                if (b) {\n                    g();\n                }\n            }\n        }\n".to_string(),
            "        while (a) {\n            if (b) {\n                g();\n            }\n        }\n".to_string(),
        ] {
            assert_eq!(f(&t), t);
        }
    }

    /// Method body `lines` (each indented 8 under 4 of the method's) through
    /// [`declare_at_assign`].
    fn declared_at(lines: &[&str]) -> Vec<String> {
        let text: String = lines.iter().map(|l| format!("        {l}\n")).collect();
        declare_at_assign(&format!("    void m() {{\n{text}    }}\n"))
            .lines()
            .skip(1)
            .filter(|l| *l != "    }")
            .map(|l| l.strip_prefix("        ").unwrap_or(l).to_string())
            .collect()
    }

    #[test]
    fn declared_at_assign() {
        // At its first assignment, with all after it in its block.
        assert_eq!(
            declared_at(&[
                "int x;",
                "f();",
                "x = g();",
                "h(x);",
                "if (c) {",
                "    x = 2;",
                "}",
                "h(x);"
            ]),
            [
                "f();",
                "int x = g();",
                "h(x);",
                "if (c) {",
                "    x = 2;",
                "}",
                "h(x);"
            ]
        );
        // Inside a block, named only there.
        assert_eq!(
            declared_at(&["String s;", "if (c) {", "    s = a();", "    h(s);", "}"]),
            ["if (c) {", "    String s = a();", "    h(s);", "}"]
        );
        // A call's value named nowhere else is dropped; another's kept declared.
        assert_eq!(
            declared_at(&["Object o;", "o = new Thread();"]),
            ["new Thread();"]
        );
        assert_eq!(declared_at(&["int i;", "i = a + 1;"]), ["int i = a + 1;"]);
        // Left as they are: named past the assignment's block, first named otherwise,
        // named on its own right, declared again, assigned with more on the line.
        for body in [
            &["int x;", "if (c) {", "    x = 1;", "}", "h(x);"][..],
            &[
                "int x;",
                "if (c) {",
                "    x = 1;",
                "} else {",
                "    x = 2;",
                "}",
                "h(x);",
            ],
            &["int x;", "h(x);", "x = 1;"],
            &["int x;", "x = x + 1;"],
            &["int x;", "x = 1;", "{", "    int x = 2;", "}"],
            &["int x;", "x += 1;"],
            &["int x;", "x = f(", "    1);"],
            &["int x = 0;", "x = 1;", "h(x);"],
        ] {
            assert_eq!(declared_at(body), body, "{body:?}");
        }
        // One of a block, another of the name in a later block.
        assert_eq!(
            declared_at(&[
                "if (c) {",
                "    int x;",
                "    x = 1;",
                "    h(x);",
                "}",
                "if (d) {",
                "    int x;",
                "    x = 2;",
                "    h(x);",
                "}",
            ]),
            [
                "if (c) {",
                "    int x = 1;",
                "    h(x);",
                "}",
                "if (d) {",
                "    int x = 2;",
                "    h(x);",
                "}",
            ]
        );
        // Jumps: a label indented less, or one between (control may come back).
        for body in [
            &[
                "int x;",
                "x = f();",
                "if (c) {",
                "    goto L1;",
                "}",
                "L1:",
                "h(x);",
            ][..],
            &["int x;", "x = f();", "h(x);", "L1:", "h(x);"],
        ] {
            assert_eq!(declared_at(body), body, "{body:?}");
        }
        let text =
            "    void m() {\n        int x;\n        x = f();\n    L1:\n        h(x);\n    }\n";
        assert_eq!(declare_at_assign(text), text);
        // Cases, a try, a loop: within the block, or kept.
        assert_eq!(
            declared_at(&[
                "int x;",
                "switch (k) {",
                "    case 1: {",
                "        x = f();",
                "        h(x);",
                "    }",
                "}"
            ]),
            [
                "switch (k) {",
                "    case 1: {",
                "        int x = f();",
                "        h(x);",
                "    }",
                "}"
            ]
        );
        for body in [
            &[
                "int x;",
                "switch (k) {",
                "    case 1: {",
                "        x = 1;",
                "    }",
                "    case 2: {",
                "        h(x);",
                "    }",
                "}",
            ][..],
            &[
                "int x;",
                "try {",
                "    x = f();",
                "} catch (E e) {",
                "    h(x);",
                "}",
            ],
            &["int x;", "do {", "    x = f();", "} while (x > 0);"],
        ] {
            assert_eq!(declared_at(body), body, "{body:?}");
        }
        // Each of several, the later ones too.
        assert_eq!(
            declared_at(&["int a;", "int b;", "a = 1;", "b = a;", "h(b);"]),
            ["int a = 1;", "int b = a;", "h(b);"]
        );
        // Comments and members of the name's are no naming of it.
        assert_eq!(
            declared_at(&["int x;", "// x", "o.x = 1;", "x = 2;", "h(x);"]),
            ["// x", "o.x = 1;", "int x = 2;", "h(x);"]
        );
    }

    /// Method body `lines` of a method returning `ret` through [`inline_single_use`].
    fn inlined(ret: &str, lines: &[&str]) -> Vec<String> {
        let text: String = lines.iter().map(|l| format!("        {l}\n")).collect();
        inline_single_use(
            &format!("    public {ret} m() {{\n{text}    }}\n"),
            &HashSet::new(),
        )
        .lines()
        .skip(1)
        .filter(|l| *l != "    }")
        .map(|l| l.strip_prefix("        ").unwrap_or(l).to_string())
        .collect()
    }

    #[test]
    fn chosen_values() {
        // `if (c) { z = a; break L; } z = b;` as `z = !c ? b : a`, where Java gives the
        // choice `z`'s type.
        let block = |ty: &str, c: &str, a: &str, b: &str| {
            [
                "    void f() {".to_string(),
                format!("        {ty} z;"),
                "        L0: {".to_string(),
                format!("            if ({c}) {{"),
                format!("                z = {a};"),
                "                break L0;".to_string(),
                "            }".to_string(),
                format!("            z = {b};"),
                "        }".to_string(),
                "        g(z);".to_string(),
                "    }\n".to_string(),
            ]
            .join("\n")
        };
        let folded = |ty: &str, v: &str| {
            format!("    void f() {{\n        {ty} z;\n        z = {v};\n        g(z);\n    }}\n")
        };
        let f = |ty, c, a, b| fold_booleans(&block(ty, c, a, b));
        assert_eq!(f("int", "!q", "8", "0"), folded("int", "q ? 0 : 8"));
        assert_eq!(
            f("Object", "s == null", "null", "s"),
            folded("Object", "s != null ? s : null")
        );
        assert_eq!(f("String", "q", "s", "t"), folded("String", "!q ? t : s"));
        // A constant of a narrower type cast; a double from a double only; of a wide
        // class, one value no boxed number.
        assert_eq!(
            f("byte", "!q", "1", "0"),
            folded("byte", "q ? (byte) 0 : (byte) 1")
        );
        assert_eq!(
            f("char", "!q", "'a'", "65"),
            folded("char", "q ? (char) 65 : 'a'")
        );
        assert_eq!(
            f("double", "!q", "1.0d", "i"),
            folded("double", "q ? i : 1.0d")
        );
        assert_eq!(
            f("Object", "!q", "this", "h()"),
            folded("Object", "q ? h() : this")
        );
        assert_eq!(
            f("Number", "!q", "x", "new Big(1)"),
            folded("Number", "q ? new Big(1) : x")
        );
        assert_eq!(
            f("java.io.Serializable", "!q", "(String) x", "y"),
            folded("java.io.Serializable", "q ? y : (String) x")
        );
        assert_eq!(f("int[]", "!q", "a", "b"), folded("int[]", "q ? b : a"));
        // Constants of another type than a narrow `z`'s, noted or not, each cast.
        assert_eq!(
            f("short", "!q", "200 /* 0xc8 */", "bs[0]"),
            folded("short", "q ? bs[0] : (short) 200 /* 0xc8 */")
        );
        assert_eq!(
            f("short", "!q", "'a'", "s"),
            folded("short", "q ? s : (short) 'a'")
        );
        // A boxed number from `null`, or from two of its class.
        assert_eq!(
            f("Integer", "!q", "null", "i"),
            folded("Integer", "q ? i : null")
        );
        assert_eq!(
            f("java.lang.Integer", "!q", "(Integer) x", "new Integer(1)"),
            folded("java.lang.Integer", "q ? new Integer(1) : (Integer) x")
        );
        assert_eq!(
            f("Object", "!q", "new int[2][3]", "(Long) o"),
            folded("Object", "q ? (Long) o : new int[2][3]")
        );
        // An annotated parameter's type, the annotation off.
        let annotated = block("Object", "q", "(String) x", "y").replace(
            "    void f() {
        Object z;
",
            "    void f(@Nullable Object z) {
",
        );
        assert_eq!(
            fold_booleans(&annotated),
            "    void f(@Nullable Object z) {
        z = !q ? y : (String) x;
        g(z);
    }
"
        );
        let annotated = block("Object", "q", "(Integer) a", "(Long) o").replace(
            "    void f() {
        Object z;
",
            "    void f(@Nullable Object z) {
",
        );
        assert_eq!(fold_booleans(&annotated), annotated);
        // A parameter after one of a type with arguments.
        let generic = block("short", "q", "1", "2").replace(
            "    void f() {\n        short z;\n",
            "    void f(Map<K, V> m, short z) {\n",
        );
        assert_eq!(
            fold_booleans(&generic),
            "    void f(Map<K, V> m, short z) {\n        z = !q ? (short) 2 : (short) 1;\n        \
             g(z);\n    }\n"
        );
        // The type of the method's own variable: a parameter's, not one of the same name
        // in another method.
        let other = "    void e() {\n        byte z;\n        g(z);\n    }\n";
        let param = block("int", "q", "1000", "2")
            .replace("    void f() {\n        int z;\n", "    void f(int z) {\n");
        assert_eq!(
            fold_booleans(&format!("{other}{param}")),
            format!(
                "{other}    void f(int z) {{\n        z = !q ? 2 : 1000;\n        g(z);\n    }}\n"
            )
        );
        // Kept: a choice Java would type otherwise, values not plain, no declaration.
        for t in [
            block("double", "!q", "i", "j"),
            block("Object", "!q", "a", "b"),
            block("Object", "!q", "(Integer) a", "(Long) b"),
            block("Comparable<T>", "!q", "new Integer(1)", "x"),
            block("int", "!q", "a ? 1 : 2", "0"),
            block("int", "!q", "x = 1", "0"),
            block("int", "!q", "x += 1", "0"),
            block("int", "!q", "x++", "0"),
            block("double", "!q", "f", "1 - id"),
            block("double", "!q", "f", "0x7ffffffd"),
            block("double", "!q", "f", "(double) a + b"),
            block("Integer", "!q", "i", "o"),
            block("Integer", "!q", "(Integer) o", "i"),
            block("Integer", "!q", "(Integer) p + q", "(Integer) o"),
            block("Integer", "!q", "new Integer(1).hashCode()", "(Integer) o"),
            block("Object", "!q", "new Foo().getI()", "(Long) o"),
            block("Object", "!q", "\"a\".length()", "(Long) o"),
            block("Object", "!q", "(Foo) a + b", "(Long) o"),
            block("Object", "!q", "(Foo) -a", "(Long) o"),
            block("@Nullable Object", "!q", "(Integer) a", "(Long) o"),
            block("@A(x = 1) final Integer", "!q", "o", "1"),
            block("Runnable", "!q", "() -> h()", "r"),
            block("boolean", "!q", "x", "true"),
            block("int", "a ? b : c", "1", "0"),
            block("int", "!q", "8", "0").replace("        int z;\n", ""),
        ] {
            assert_eq!(fold_booleans(&t), t);
        }
    }

    #[test]
    fn values_into_arguments() {
        // Types the text tells.
        for (e, t) in [
            ("1", Some("int")),
            ("-3", Some("int")),
            ("0x7f", Some("int")),
            ("127 /* 0x7f */", Some("int")),
            ("1L", Some("long")),
            ("1.0f", Some("float")),
            ("1.5", Some("double")),
            ("2.0d", Some("double")),
            ("1e3", Some("double")),
            ("'a'", Some("char")),
            ("true", Some("boolean")),
            ("(byte) 1", Some("byte")),
            ("c ? 1 : 0", Some("int")),
            ("c ? (byte) 1 : (byte) 0", Some("byte")),
            ("c ? 1 : 1L", None),
            ("x", None),
            ("f()", None),
            ("(Integer) x", None),
            ("'a' + 'b'", None),
            ("'\\''", Some("char")),
        ] {
            assert_eq!(known_type(e), t, "{e}");
        }
        // A whole argument, of a type known to be the variable's, after only literals and
        // the method's variables; a constant choice cast written with each constant cast.
        assert_eq!(
            inlined("void", &["int i = z ? 0 : 8;", "useInt(i);"]),
            ["useInt(z ? 0 : 8);"]
        );
        assert_eq!(
            inlined("void", &["int i = c ? 1 : 0;", "write((char) i);"]),
            ["write(c ? (char) 1 : (char) 0);"]
        );
        assert_eq!(
            inlined("void", &["int i = c ? 1 : 0;", "write((long) i);"]),
            ["write(c ? 1L : 0L);"]
        );
        assert_eq!(
            inlined("void", &["int i = c ? 1 : 0;", "write((double) i);"]),
            ["write(c ? 1.0d : 0.0d);"]
        );
        assert_eq!(
            inlined(
                "void",
                &["int k = 2;", "int i = c ? 1 : 0;", "h(1, k, i, k);"]
            ),
            ["int k = 2;", "h(1, k, c ? 1 : 0, k);"]
        );
        assert_eq!(
            inlined("void", &["int i = c ? 1 : 0;", "this.put(i);"]),
            ["this.put(c ? 1 : 0);"]
        );
        assert_eq!(
            inlined("int", &["int i = c ? 1 : 0;", "return f(i);"]),
            ["return f(c ? 1 : 0);"]
        );
        assert_eq!(
            inlined("void", &["int i = 5;", "write((byte) i);"]),
            ["write((byte) 5);"]
        );
        // Only a plain constant takes a suffix or a cast of its own: not a cast one, an
        // octal one; a hexadecimal one no `.0`.
        assert_eq!(
            inlined("void", &["int i = c ? (int) 1 : 0;", "write((long) i);"]),
            ["write((long) (c ? (int) 1 : 0));"]
        );
        assert_eq!(
            inlined("void", &["int i = c ? (int) 'a' : 0;", "write((long) i);"]),
            ["write((long) (c ? (int) 'a' : 0));"]
        );
        assert_eq!(
            inlined("void", &["int i = c ? -0x10 : 0;", "write((float) i);"]),
            ["write(c ? (float) -0x10 : 0.0f);"]
        );
        assert_eq!(
            inlined("void", &["int i = c ? 010 : 0;", "write((float) i);"]),
            ["write((float) (c ? 010 : 0));"]
        );
        assert_eq!(
            inlined("void", &["int i = c ? 0xffffffff : 0;", "write((long) i);"]),
            ["write(c ? (long) 0xffffffff : 0L);"]
        );
        // Kept: a call, a field or another object before it; a type not known to be the
        // variable's; not a whole argument.
        for body in [
            &["int i = c ? 1 : 0;", "h(g(), i);"][..],
            &["int i = c ? 1 : 0;", "h(this.f, i);"],
            &["int i = c ? 1 : 0;", "o.h(i);"],
            &["int i = f();", "h(i);"],
            &["long j = c ? 1 : 0;", "h(j);"],
            &["int i = c ? 1 : 0;", "h(i + 1);"],
            &["int i = c ? 1 : 0;", "h((Object) i);"],
            &["int k = 1;", "int i = (k = g()) > 0 ? 1 : 0;", "h(k, i);"],
            &["char ch = 'a' + 'b';", "sb.append(ch);"],
        ] {
            let kept: Vec<String> = body.iter().map(|l| l.to_string()).collect();
            assert_eq!(inlined("void", body), kept);
        }
    }

    #[test]
    fn inlined_single_use() {
        // Returned by a method returning its type; one variable of the type taking it;
        // an element of an array of its type, the array then returned.
        assert_eq!(
            inlined("int[]", &["int[] a = f();", "return a;"]),
            ["return f();"]
        );
        assert_eq!(
            inlined("void", &["String s = f();", "String t = s;", "h(t, t);"]),
            ["String t = f();", "h(t, t);"]
        );
        assert_eq!(
            inlined(
                "String[]",
                &[
                    "String s = \"1\";",
                    "String[] a = new String[]{s, \"2\"};",
                    "return a;"
                ]
            ),
            ["return new String[]{\"1\", \"2\"};"]
        );
        assert_eq!(
            inlined(
                "int[]",
                &["int b = g();", "int[] a = new int[]{1, b};", "return a;"]
            ),
            ["return new int[]{1, g()};"]
        );
        // Named again after the statement taking it: kept. An element of an array within
        // one with a call before it: kept.
        for body in [
            &["int a = f();", "int b = a;", "h(a);"][..],
            &[
                "int b = g();",
                "int[][] a = new int[][]{f(), new int[]{b}};",
                "h(a);",
            ],
        ] {
            assert_eq!(inlined("void", body), body, "{body:?}");
        }
        // Named by debug information (whatever its note): kept.
        let text = "    int m() {\n        int i = f();\n        // restart local v0\n        return i;\n    }\n";
        let kept = HashSet::from(["i".to_string()]);
        assert_eq!(inline_single_use(text, &kept), text);
        assert_ne!(inline_single_use(text, &HashSet::new()), text);
        // Before it in the array: a field, an element, a division (each read or done
        // before the value, which may change it or not be reached): kept.
        for body in [
            &["int b = g();", "int[] a = new int[]{H.count, b};", "h(a);"][..],
            &["int b = g();", "int[] a = new int[]{c[0], b};", "h(a);"],
            &["int b = g();", "int[] a = new int[]{1 / x, b};", "h(a);"],
            &["int b = g();", "int[] a = new int[]{count, b};", "h(a);"],
        ] {
            assert_eq!(inlined("void", body), body, "{body:?}");
        }
        // After literals and the method's variables: inlined.
        let text = "    int[] m(int p /* v1 */) {\n        int q = 2;\n        h(q);\n        int b = g();\n        int[] a = new int[]{1, 'c', \"s\", -2L, 100000 /* 0x186a0 */, p, q, b};\n        h(a);\n    }\n";
        assert!(
            inline_single_use(text, &HashSet::new())
                .contains("new int[]{1, 'c', \"s\", -2L, 100000 /* 0x186a0 */, p, q, g()};"),
            "{}",
            inline_single_use(text, &HashSet::new())
        );
        // Inlined in turn: the one before then taken by the same statement.
        assert_eq!(
            inlined(
                "void",
                &[
                    "int b = g();",
                    "int c = f();",
                    "int[] a = new int[]{b, c};",
                    "h(a);"
                ]
            ),
            ["int[] a = new int[]{g(), f()};", "h(a);"]
        );
        // Part of an element: kept.
        for body in [
            &["int b = c ? 1 : 2;", "int[] a = new int[]{1 + b};", "h(a);"][..],
            &["int b = c ? 1 : 2;", "int[] a = new int[]{b + 1};", "h(a);"],
        ] {
            assert_eq!(inlined("void", body), body, "{body:?}");
        }
        // Something called before it in the array: kept there (the array is returned).
        assert_eq!(
            inlined(
                "int[]",
                &["int b = g();", "int[] a = new int[]{h(), b};", "return a;"]
            ),
            ["int b = g();", "return new int[]{h(), b};"]
        );
        // Comments between are passed over.
        assert_eq!(
            inlined("int", &["int a = f();", "// line 3", "return a;"]),
            ["// line 3", "return f();"]
        );
        // A cast `null` named nowhere after: gone.
        assert_eq!(
            inlined(
                "void",
                &["String s = (String) null;", "this((String) null, 1);"]
            ),
            ["this((String) null, 1);"]
        );
        // Named after, by a debug note, after a label, or not a cast `null`: kept.
        for body in [
            &["String s = (String) null;", "h(1);", "h(s);"][..],
            &[
                "String s = (String) null;",
                "h(1);",
                "// local v0: String s",
            ],
            &["String s = (String) null;", "L1:", "h(1);"],
            &["String s = (String) f();", "h(1);"],
            &["String s = null;", "h(1);"],
        ] {
            assert_eq!(inlined("void", body), body, "{body:?}");
        }
        // Kept: another return type, another variable type, used twice, used later,
        // named by debug information, something called before it in the array, another
        // statement, a label after, the next statement in another block.
        for (ret, body) in [
            ("long", &["int a = f();", "return a;"][..]),
            ("Object", &["int a = f();", "return a;"]),
            ("void", &["int a = f();", "long b = a;", "h(b, b);"]),
            ("int", &["int a = f();", "return a + a;"]),
            ("void", &["int a = f();", "h(1);", "h(a);"]),
            ("int", &["int a = f();", "return a;", "// local v0: int a"]),
            (
                "int[]",
                &["int b = g();", "long[] a = new long[]{b};", "return a;"],
            ),
            ("void", &["int a = f();", "h(a);"]),
            ("int", &["int a = f();", "return a;", "L1:", "h(a);"]),
            ("int", &["int a = f();", "if (c) {", "    return a;", "}"]),
        ] {
            assert_eq!(inlined(ret, body), body, "{body:?}");
        }
        // A label indented less (a method keeping its jumps): kept.
        let text = "    int m() {\n        int a = f();\n        return a;\n    L1:\n        h(a);\n    }\n";
        assert_eq!(inline_single_use(text, &HashSet::new()), text);
    }

    #[test]
    fn caught_names() {
        let text = "    void m() {\n        try {\n            f();\n        } catch (java.io.IOException $e) {\n            g($e);\n        } catch (java.lang.Throwable x) {\n            throw x;\n        }\n        try {\n            f();\n        } catch (java.lang.Error e) {\n        }\n        try {\n            f();\n        } catch (java.lang.Error ex) {\n            // e\n        } catch (A | B y) {\n            h(\"y\", this.y);\n        }\n        try {\n            f();\n        } catch (java.lang.Exception named) {\n            g(named);\n        }\n    }\n";
        let kept = HashSet::from(["named".to_string()]);
        assert_eq!(
            name_catches(text, &kept),
            "    void m() {\n        try {\n            f();\n        } catch (java.io.IOException e) {\n            g(e);\n        } catch (java.lang.Throwable th) {\n            throw th;\n        }\n        try {\n            f();\n        } catch (java.lang.Error unused) {\n        }\n        try {\n            f();\n        } catch (java.lang.Error unused2) {\n            // e\n        } catch (A | B unused3) {\n            h(\"y\", this.y);\n        }\n        try {\n            f();\n        } catch (java.lang.Exception named) {\n            g(named);\n        }\n    }\n"
        );
        // A variable with a note after, as written; a member `e`, a blank line in the
        // handler, the variable's name as a word of its type: no matter.
        let text = "        } catch (T x /* v2 */) {
            g(x);
        }
        } catch (x.E x) {

            g(this.e, x);
        }
        } catch (T y) {
        }
";
        assert_eq!(
            name_catches(text, &HashSet::new()),
            "        } catch (T x /* v2 */) {
            g(x);
        }
        } catch (x.E e) {

            g(this.e, e);
        }
        } catch (T unused) {
        }
"
        );
        // A name the method holds otherwise: the next free one.
        let text = "    void m(int e) {\n        try {\n            f(e);\n        } catch (T x) {\n            g(x);\n        }\n    }\n";
        assert!(
            name_catches(text, &HashSet::new()).contains("} catch (T e2) {\n            g(e2);")
        );
    }

    #[test]
    fn implicit_receiver() {
        let own = "a.b.C";
        let fields = HashSet::from(["F".to_string(), "f".to_string()]);
        let text = "    void m(int f /* v1 */) {\n        this.g(a.b.C.h(1), this.x, a.b.C.F, f);\n        a.b.C.f = 1;\n        q.a.b.C.h(); a.b.C.D.h(); o.a.b.C.F = 2;\n        a.b.C.this.g(); x.this.g(); this.<T>g();\n        s(\"this.g()\"); // a.b.C.h()\n    }\n";
        assert_eq!(
            implicit_receivers(text, own, &fields, Some(&HashSet::new())),
            "    void m(int f /* v1 */) {\n        g(h(1), this.x, F, f);\n        a.b.C.f = 1;\n        q.a.b.C.h(); a.b.C.D.h(); o.a.b.C.F = 2;\n        a.b.C.this.g(); x.this.g(); this.<T>g();\n        s(\"this.g()\"); // a.b.C.h()\n    }\n"
        );
        // A class in no package.
        assert_eq!(
            implicit_receivers("C.h(C.F);", "C", &fields, Some(&HashSet::new())),
            "h(F);"
        );
        // Words apart, other words, `this` not followed by a member, a field of `this`:
        // as written.
        for t in ["a.b(C.h());", "a.x.C.h();", "f(this, g());", "f(this.F);"] {
            assert_eq!(
                implicit_receivers(t, own, &fields, Some(&HashSet::new())),
                t
            );
        }
        // A static field's member: through the field.
        assert_eq!(
            implicit_receivers("C.F.g();", "C", &fields, Some(&HashSet::new())),
            "F.g();"
        );
        // A static method that an instance one of its name could stand for (one the class
        // has, or any where it may inherit some): qualified.
        let inst = HashSet::from(["h".to_string()]);
        assert_eq!(
            implicit_receivers("C.h(); C.k();", "C", &fields, Some(&inst)),
            "C.h(); k();"
        );
        assert_eq!(
            implicit_receivers("C.h(); this.g();", "C", &fields, None),
            "C.h(); g();"
        );
        // A member class (no static field of that name): as written.
        assert_eq!(
            implicit_receivers("C.D d = C.G;", "C", &fields, Some(&HashSet::new())),
            "C.D d = C.G;"
        );
        assert_eq!(
            implicit_receivers("f(C.class, C.this);", "C", &fields, Some(&HashSet::new())),
            "f(C.class, C.this);"
        );
        // A variable named as the class: its members as written.
        let text = "C C = f(); C.h(); this.g();";
        assert_eq!(
            implicit_receivers(text, "C", &fields, Some(&HashSet::new())),
            "C C = f(); C.h(); g();"
        );
    }

    #[test]
    fn iterable_for_each_from_iterator_loops() {
        use super::iterable_for_each;
        let m = |body: &str| format!("    void f(List a) {{\n{body}    }}\n");
        let src = "        java.util.Iterator it = a.iterator();\n        // line 2\n        while (it.hasNext()) {\n            // line 3\n            java.lang.Object next = it.next();\n            String s = (String) next;\n            x(s);\n        }\n        y();\n";
        let want = "        // line 2\n        for (java.lang.Object next : a) {\n            // line 3\n            String s = (String) next;\n            x(s);\n        }\n        y();\n";
        assert_eq!(iterable_for_each(&m(src)), m(want));
        // The element kept in a variable declared before the loop (read past it): left.
        let read = src.replace("        y();\n", "        y(s);\n");
        let kept = read.replace("String s = (String) next;", "s = (String) next;");
        assert_eq!(iterable_for_each(&m(&kept)), m(&kept));
        let kept = read.replace("String s = (String) next;", "s = next;");
        assert_eq!(iterable_for_each(&m(&kept)), m(&kept));
        // Not read past the loop: a for-each.
        let unread = src.replace("String s = (String) next;", "s = (String) next;");
        assert!(iterable_for_each(&m(&unread)).contains("for (java.lang.Object next : a) {"));
        // A type argument (the element still `Object`); a label; an iterable in brackets,
        // or with a literal.
        let own = src.replace("Iterator it", "Iterator<String> it");
        assert!(
            iterable_for_each(&m(&own)).contains("        for (java.lang.Object next : a) {\n")
        );
        let taken = src.replace("a.iterator()", "((java.util.Map) a).keySet().iterator()");
        let out = iterable_for_each(&m(&taken));
        assert!(
            out.contains(" next : ((java.util.Map) a).keySet()) {\n"),
            "{out}"
        );
        let brackets = src.replace("a.iterator()", "(c ? a : b).iterator()");
        assert!(iterable_for_each(&m(&brackets)).contains(" next : c ? a : b) {\n"));
        let labeled = src.replace("        while (", "        L: while (");
        assert!(
            iterable_for_each(&m(&labeled))
                .contains("        L: for (java.lang.Object next : a) {\n")
        );
        let cast = src.replace("a.iterator()", "((List) a).iterator()");
        assert!(
            iterable_for_each(&m(&cast))
                .contains("        for (java.lang.Object next : (List) a) {\n")
        );
        let lit = src.replace("a.iterator()", "m.get(\"; \").iterator()");
        let out = iterable_for_each(&m(&lit));
        assert!(
            out.contains("        for (java.lang.Object next : m.get(\"; \")) {\n"),
            "{out}"
        );
        // Declarations of a literal between: they stay before it.
        let lits = src.replace(
            "        // line 2\n",
            "        boolean z = false;\n        String t = \"a\";\n",
        );
        let out = iterable_for_each(&m(&lits));
        assert!(out.contains("        boolean z = false;\n        String t = \"a\";\n        for (java.lang.Object next : a) {\n"), "{out}");
        assert!(!out.contains("iterator"), "{out}");
        let short = src.replace("java.lang.Object next", "Object next");
        assert!(iterable_for_each(&m(&short)).contains("        for (Object next : a) {\n"));
        // Left: `it` named again (in the body or after it), another element type, the read
        // not first or of another iterator, another declaration, a comment on a line
        // changed, `super`'s.
        for left in [
            src.replace("            x(s);\n", "            it.remove();\n"),
            src.replace("        y();\n", "        y(it);\n"),
            src.replace("java.lang.Object next", "String next"),
            src.replace("            // line 3\n", "            z();\n"),
            src.replace("= it.next();", "= other.next();"),
            src.replace("Iterator it", "ListIterator it"),
            src.replace("a.iterator();", "a.iterator(); // c"),
            src.replace("it.next();", "it.next(); // c"),
            src.replace("a.iterator()", "super.iterator()"),
            src.replace("a.iterator()", "a.listIterator()"),
            src.replace("Iterator it", "Iterator<String> it")
                .replace("java.lang.Object next", "String next"),
            src.replace("a.iterator()", "(java.util.Iterator) a.iterator()"),
            src.replace("a.iterator()", "c ? a.iterator() : b.iterator()"),
            src.replace("a.iterator()", "this.f = a.iterator()"),
            src.replace("a.iterator()", "!a.iterator()"),
            src.replace("a.iterator()", "-a.iterator()"),
            src.replace("a.iterator()", "(java.util.List) a.b().iterator()"),
            src.replace("a.iterator()", "p.Foo.a.iterator()")
                .replace("        // line 2\n", "        boolean p = false;\n"),
            src.replace("        // line 2\n", "        z();\n"),
            src.replace("        // line 2\n", "        int z = f();\n"),
            src.replace("        // line 2\n", "        int z = 0; // c\n"),
            src.replace("        // line 2\n", "            int z = 0;\n"),
        ] {
            assert_eq!(iterable_for_each(&m(&left)), m(&left), "{left}");
        }
    }

    #[test]
    fn else_chains_from_breaks_out_of_a_block() {
        use super::{else_chains, switch_breaks};
        let m = |body: &str| format!("    int f(String s) {{\n{body}    }}\n");
        let src = "        int r;\n        L: {\n            if (s.equals(\"a\")) {\n                r = 1;\n                break L;\n            }\n            // line 3\n            if (b) {\n                r = 2;\n                // c\n                break L;\n            }\n            r = 3;\n        }\n        return r;\n";
        let want = "        int r;\n        L: {\n            if (s.equals(\"a\")) {\n                r = 1;\n            } else if (b) {\n                // line 3\n                r = 2;\n                // c\n            } else {\n                r = 3;\n            }\n        }\n        return r;\n";
        assert_eq!(else_chains(&m(src)), m(want));
        // The label no jump names: gone after.
        let bare = "        int r;\n        if (s.equals(\"a\")) {\n            r = 1;\n        } else if (b) {\n            // line 3\n            r = 2;\n            // c\n        } else {\n            r = 3;\n        }\n        return r;\n";
        assert_eq!(switch_breaks(&else_chains(&m(src))), m(bare));
        // Within an `if`'s branch that goes on to the end: as well.
        let nested = src
            .replace("            r = 3;\n", "            if (c) {\n                r = 3;\n                if (d) {\n                    r = 4;\n                    break L;\n                }\n                r = 5;\n            }\n");
        let out = else_chains(&m(&nested));
        assert!(!out.contains("break L;"), "{out}");
        assert!(out.contains("                    r = 4;\n                } else {\n                    r = 5;\n                }\n"), "{out}");
        // Left (the `break` kept): a loop's block, an `else` already, nothing else in the
        // branch, a `break` of another label, a comment on its line, nothing after it.
        let first = "                r = 1;\n                break L;\n            }\n";
        for (left, kept) in [
            (src.replace("        L: {\n", "        L: while (x) {\n"), first),
            (
                src.replace(
                    "                break L;\n            }\n            // line 3\n",
                    "                break L;\n            } else {\n                r = 0;\n            }\n            // line 3\n",
                ),
                "                r = 1;\n                break L;\n            } else {\n",
            ),
            (
                src.replace("                r = 1;\n                break L;\n", "                break L;\n"),
                "            if (s.equals(\"a\")) {\n                break L;\n            }\n",
            ),
            (
                src.replace("                r = 1;\n                break L;\n", "                r = 1;\n                break M;\n"),
                "                r = 1;\n                break M;\n            }\n",
            ),
            (
                src.replace("                r = 1;\n                break L;\n", "                r = 1;\n                break L; // c\n"),
                "                break L; // c\n            }\n",
            ),

        ] {
            let out = else_chains(&m(&left));
            assert!(out.contains(kept), "{out}");
        }
        // Nothing after the chain: no `else`, the `break`s just go.
        let none = src.replace("            r = 3;\n", "");
        let want_none = "        int r;\n        L: {\n            if (s.equals(\"a\")) {\n                r = 1;\n            } else if (b) {\n                // line 3\n                r = 2;\n                // c\n            }\n        }\n        return r;\n";
        assert_eq!(else_chains(&m(&none)), m(want_none));
        // A long chain: written in one round (no `break` left, each `if` a level in).
        let long: String = (0..600)
            .map(|k| format!("            if (c{k}) {{\n                s({k});\n                break L;\n            }}\n"))
            .collect();
        let long = format!("        L: {{\n{long}            t();\n        }}\n");
        let out = else_chains(&m(&long));
        assert!(!out.contains("break L;"));
        assert!(out.contains("            } else if (c599) {\n                s(599);\n            } else {\n                t();\n            }\n"));
        // Within a `try`: left (its `finally` comes between).
        let tried = "        L: {\n            try {\n                if (a) {\n                    r = 1;\n                    break L;\n                }\n                r = 3;\n            } finally {\n                f();\n            }\n        }\n";
        assert_eq!(else_chains(&m(tried)), m(tried));
        // An `else` holding one `if` chain, a comment before it: `else if`, the comment first
        // in its branch.
        let lone = "        if (a) {\n            x();\n        } else {\n            // n\n            if (b) {\n                y();\n            } else {\n                z();\n            }\n        }\n";
        let want_lone = "        if (a) {\n            x();\n        } else if (b) {\n            // n\n            y();\n        } else {\n            z();\n        }\n";
        assert_eq!(else_chains(&m(lone)), m(want_lone));
        // An `else` holding more than the `if` chain: no `else if`.
        let more = "        if (a) {\n            x();\n        } else {\n            if (b) {\n                y();\n            }\n            z();\n        }\n";
        assert_eq!(else_chains(&m(more)), m(more));

        // `if`s and statements taking turns: nested no deeper than `DEEPEST_ELSE` (the
        // `break`s past it stay), each round's text taken from the work.
        let turns: String = (0..300)
            .map(|k| format!("            if (c{k}) {{\n                s({k});\n                break L;\n            }}\n            t({k});\n"))
            .collect();
        let turns = format!("        L: {{\n{turns}        }}\n");
        let out = else_chains(&m(&turns));
        let deepest = out.lines().map(|l| l.len() - l.trim_start().len()).max();
        assert!(
            deepest.is_some_and(|d| d <= super::DEEPEST_ELSE + 8),
            "{deepest:?}"
        );
        assert!(out.contains("break L;") && out.contains("} else {"));
        // A long chain whose end does not reach its label's (in a loop): looked at once.
        let looped: String = (0..2000)
            .map(|k| format!("                if (c{k}) {{\n                    s({k});\n                    break L;\n                }}\n"))
            .collect();
        let looped = format!(
            "        L: {{\n            while (x) {{\n{looped}            }}\n        }}\n"
        );
        let before = super::tidy_begin(1 << 20);
        let out = else_chains(&m(&looped));
        assert!(!super::spent(), "out of work");
        super::tidy_end(before);
        assert_eq!(out, m(&looped));
        // `if (c) break L;` lines in a loop (none reaching `L`'s end): looked at once.
        let skipping: String = (0..2000)
            .map(|k| format!("                if (c{k}) break L;\n                s({k});\n"))
            .collect();
        let skipping = format!(
            "        L: {{\n            while (x) {{\n{skipping}            }}\n        }}\n"
        );
        let before = super::tidy_begin(1 << 20);
        let out = else_chains(&m(&skipping));
        assert!(!super::spent(), "out of work");
        super::tidy_end(before);
        assert_eq!(out, m(&skipping));
        // Many blocks rewritten: the lines after each, moved, taken from the work (beyond
        // what the same blocks not rewritten take), for chains and for `if (c) break L;`.
        for block in [
            "        L{k}: {\n            if (a) {\n                x();\n                break {l};\n            }\n            y();\n        }\n",
            "        L{k}: {\n            if (a) break {l};\n            y();\n        }\n",
        ] {
            let many = |own: bool| -> String {
                (0..4000)
                    .map(|k| {
                        let l = if own {
                            format!("L{k}")
                        } else {
                            "M".to_string()
                        };
                        block.replace("{k}", &k.to_string()).replace("{l}", &l)
                    })
                    .collect()
            };
            let moved = super::work_of(|| else_chains(&m(&many(true))));
            let left = super::work_of(|| else_chains(&m(&many(false))));
            assert!(moved > left + 500_000, "{moved} {left}");
        }
        // A chain not reaching its label's end, a chain in a branch of it that does.
        let inner = "        M: {\n            L: {\n                if (a) {\n                    if (b) {\n                        f();\n                        break L;\n                    }\n                    g();\n                    break M;\n                }\n            }\n            k();\n        }\n";
        let out = else_chains(&m(inner));
        assert!(out.contains("                        f();\n                    } else {\n                        g();\n"), "{out}");
        // `if (c) break L;` with code after it to the end of `L`: `if (!c) { .. }`, an
        // `else` holding it alone then `else if`.
        let skip = "        L: {\n            if (a) {\n                f(1);\n            } else {\n                // line 16\n                if (!s.equals(\"c\")) break L;\n                // line 17\n                f(3);\n            }\n        }\n";
        let want_skip = "        if (a) {\n            f(1);\n        } else if (s.equals(\"c\")) {\n            // line 16\n            // line 17\n            f(3);\n        }\n";
        assert_eq!(switch_breaks(&else_chains(&m(skip))), m(want_skip));
        // Left: nothing after it, a label whose end it does not reach, a loop's label.
        for kept in [
            "        L: {\n            f();\n            if (a) break L;\n            // n\n        }\n",
            "        L: {\n            if (a) break L;\n            f();\n            g: while (b) {\n            }\n            h();\n        }\n        L2: {\n            if (a) break L;\n            f();\n        }\n",
            "        L: while (b) {\n            if (a) break L;\n            f();\n        }\n",
        ] {
            let out = else_chains(&m(kept));
            assert!(out.contains("if (a) break L;"), "{out}");
        }
    }

    #[test]
    fn loop_tails_ending_in_a_break() {
        use super::loop_tails;
        let m = |body: &str| format!("    void f(int n) {{\n{body}    }}\n");
        // `if (c) { S continue; } break;` at a body's end: `if (!c) break; S`.
        let src = "        int i = 0;\n        while (i < n) {\n            x = a[i];\n            if (!x.ok()) {\n                // line 4\n                i++;\n                continue;\n            }\n            // line 5\n            break;\n        }\n";
        let want = "        int i = 0;\n        while (i < n) {\n            x = a[i];\n            if (x.ok()) break;\n            // line 4\n            i++;\n            // line 5\n        }\n";
        assert_eq!(loop_tails(&m(src)), m(want));
        // `if (c) continue; break;`, a `for`, a labeled `do` (jumps of its own label).
        let one = "        for (;;) {\n            f();\n            if (a != null) continue;\n            break;\n        }\n";
        let want_one =
            "        for (;;) {\n            f();\n            if (a == null) break;\n        }\n";
        assert_eq!(loop_tails(&m(one)), m(want_one));
        let named = "        C: do {\n            if (g()) {\n                h();\n                continue C;\n            }\n            break C;\n        } while (b);\n";
        let want_named = "        C: do {\n            if (!g()) break C;\n            h();\n        } while (b);\n";
        assert_eq!(loop_tails(&m(named)), m(want_named));
        // A loop within one rewritten: rewritten as well.
        let within = "        while (a) {\n            while (b) {\n                if (c) continue;\n                break;\n            }\n            if (d) {\n                f();\n                continue;\n            }\n            break;\n        }\n";
        let out = loop_tails(&m(within));
        assert!(!out.contains("continue"), "{out}");
        // Many loops: the lines after each rewrite, moved, taken from the work (beyond what
        // the same loops not rewritten take).
        let many = |jump: &str| -> String {
            (0..4000)
                .map(|k| format!("        while (a{k}) {{\n            if (c) {jump};\n            break;\n        }}\n"))
                .collect()
        };
        let moved = super::work_of(|| loop_tails(&m(&many("continue"))));
        let left = super::work_of(|| loop_tails(&m(&many("continue X"))));
        assert!(moved > left + 500_000, "{moved} {left}");
        // Left: jumps of another loop, an `else`, something after the `break`, a `break`
        // of a block, an `if` chain, a `continue` not last in the branch.
        for kept in [
            "        C: while (b) {\n            while (c) {\n                if (a) continue C;\n                break;\n            }\n        }\n",
            "        while (b) {\n            if (a) continue;\n            break L;\n        }\n",
            "        while (b) {\n            if (a) {\n                continue;\n            } else {\n                f();\n            }\n            break;\n        }\n",
            "        while (b) {\n            if (a) continue;\n            break;\n            // n\n            f();\n        }\n",
            "        while (b) {\n            if (x) {\n                f();\n            } else if (a) {\n                continue;\n            }\n            break;\n        }\n",
            "        while (b) {\n            if (a) {\n                continue;\n                // n\n                f();\n            }\n            break;\n        }\n",
            "        if (b) {\n            if (a) continue;\n            break;\n        }\n",
        ] {
            assert_eq!(loop_tails(&m(kept)), m(kept));
        }
    }

    #[test]
    fn jumps_joined_by_their_tests() {
        use super::{fold_booleans, jump_if};
        let m = |body: &str| {
            format!("    boolean f(boolean a, boolean b, boolean c) {{\n{body}    }}\n")
        };
        // The test of an `if` with no braces jumping: up to the first `) ` closing it.
        assert_eq!(
            jump_if("if (s.equals(\") \")) break L;"),
            Some(("s.equals(\") \")", "break L;"))
        );
        assert_eq!(jump_if("if (a) f();"), None);
        assert_eq!(jump_if("if (a) "), None);
        // Each round's pass over the text taken from the work: out of it, the rest stay.
        let many: String = (0..200)
            .map(|k| format!("        if (c{k}) return false;\n"))
            .collect();
        let before = super::tidy_begin(1000);
        let _ = fold_booleans(&m(&many));
        assert!(super::spent());
        super::tidy_end(before);
        // A loop's test against a constant, the loop labeled: the boolean, the label kept.
        let looped = "        C: while (a != false) {\n            if (b) break C;\n        }\n";
        assert_eq!(
            fold_booleans(&m(looped)),
            m("        C: while (a) {\n            if (b) break C;\n        }\n")
        );
        assert_eq!(jump_if("if (a) return x; g();"), None);
        assert_eq!(jump_if("if (a) returned();"), None);
        // `if (a) { if (b) jump; }` and then `if (c) jump;`: one test, the `&&` part in
        // brackets; tests against constants as the booleans.
        let src = "        boolean z;\n        L1: {\n            L0: {\n                // line 10\n                if (a) {\n                    if (b != false) break L0;\n                }\n                if (c == true) break L0;\n                z = false;\n                break L1;\n            }\n            z = true;\n        }\n        return z;\n";
        assert_eq!(
            fold_booleans(&m(src)),
            m("        // line 10\n        return (a && b) || c;\n")
        );
        // Values the other way round: the test negated.
        let other = src
            .replace("z = false;", "z = 2;")
            .replace("z = true;", "z = 1;");
        let other = other.replace("boolean z;", "int z;");
        let out = fold_booleans(&m(&other));
        assert!(
            !out.contains("break") && out.contains("!((a && b) || c) ? 2 : 1"),
            "{out}"
        );
        // `||` chains: no brackets but round `&&` parts; `return` jumps as well.
        let ret = "        if (a) return x;\n        if (b < 1 || c) return x;\n        if (d) {\n            if (e) return x;\n        }\n        return y;\n";
        assert_eq!(
            fold_booleans(&m(ret)),
            m("        if (a || b < 1 || c || (d && e)) return x;\n        return y;\n")
        );
        // Left: other jumps, a jump of another block, statements that are not jumps,
        // something else in the first `if`, an `else`.
        for kept in [
            "        if (a) break L;\n        if (b) break M;\n",
            "        if (a) f();\n        if (b) f();\n",
            "        if (a) {\n            g();\n            if (b) break L;\n        }\n",
            "        if (a) {\n            if (b) break L;\n        } else {\n            g();\n        }\n",
        ] {
            assert_eq!(fold_booleans(&m(kept)), m(kept));
        }
    }

    #[test]
    fn typed_for_each_over_generic_parameters() {
        use super::typed_for_each;
        let m = |p: &str, body: &str| format!("    void f({p}) {{\n{body}    }}\n");
        let p = "java.lang.Iterable<java.lang.String> a /* v1 */";
        let src = "        for (java.lang.Object next : a) {\n            // line 2\n            java.lang.String s = (java.lang.String) next;\n            x(s);\n        }\n";
        let want = "        for (java.lang.String s : a) {\n            // line 2\n            x(s);\n        }\n";
        assert_eq!(typed_for_each(&m(p, src)), m(p, want));
        for p in [
            "java.util.List<java.lang.String> a",
            "int k, java.util.Set<? extends java.lang.String> a",
        ] {
            assert!(
                typed_for_each(&m(p, src)).contains("for (java.lang.String s : a) {"),
                "{p}"
            );
        }
        // Left: a raw or other type, another cast, `next` named again, not a parameter.
        for (p, b) in [
            ("java.lang.Iterable a", src.to_string()),
            ("java.util.Map<java.lang.String> a", src.to_string()),
            (
                "java.util.List<? super java.lang.String> a",
                src.to_string(),
            ),
            ("com.x.List<java.lang.String> a", src.to_string()),
            ("List<java.lang.String> a", src.to_string()),
            ("java.util.Iterable<java.lang.String> a", src.to_string()),
            (
                p,
                src.replace(
                    "java.lang.String s = (java.lang.String)",
                    "java.lang.Object s = (java.lang.String)",
                ),
            ),
            (
                p,
                src.replace("(java.lang.String) next", "(java.lang.Integer) next"),
            ),
            (p, src.replace("x(s);", "x(next);")),
            (p, src.replace(": a)", ": b)")),
            (
                p,
                src.replace("            // line 2\n", "            z();\n"),
            ),
        ] {
            assert_eq!(typed_for_each(&m(p, &b)), m(p, &b), "{p} {b}");
        }
    }

    #[test]
    fn array_for_each_from_indexed_loops() {
        use super::array_for_each;
        let m = |body: &str| format!("    void f(int[] a) {{\n{body}    }}\n");
        let src = "        int length = a.length;\n        for (int i = 0; i < length; i++) {\n            // line 3\n            int n = a[i];\n            s += n;\n        }\n        y();\n";
        let want = "        for (int n : a) {\n            // line 3\n            s += n;\n        }\n        y();\n";
        assert_eq!(array_for_each(&m(src)), m(want));
        // The bound as `a.length`; a label.
        let direct = "        L: for (int i = 0; i < a.length; i++) {\n            int n = a[i];\n            s += n;\n        }\n";
        let want_direct = "        L: for (int n : a) {\n            s += n;\n        }\n";
        assert_eq!(array_for_each(&m(direct)), m(want_direct));
        // The array's declaration right before: its value in the header (a literal in it
        // too).
        let declared = format!(
            "        // line 1\n        String[] a = s.split(\"; \");\n        // line 2\n{src}"
        );
        let want_declared = format!(
            "        // line 1\n        // line 2\n{}",
            want.replace(": a)", ": s.split(\"; \"))")
        );
        assert_eq!(array_for_each(&m(&declared)), m(&want_declared));
        // Named after the loop, or with a comment on its line: the array stays.
        for kept in [
            declared.replace("        y();\n", "        y(a);\n"),
            declared.replace("(\"; \");\n", "(\"; \"); // c\n"),
            declared.replace("            s += n;\n", "            s += n + a[0];\n"),
        ] {
            let out = array_for_each(&m(&kept));
            assert!(out.contains("        for (int n : a) {\n"), "{out}");
            assert!(out.contains(" a = s.split("), "{out}");
        }
        // `null` as the array: it stays.
        let null = format!("        int[] a = null;\n{src}");
        assert!(
            array_for_each(&m(&null))
                .contains("        int[] a = null;\n        for (int n : a) {\n")
        );
        // Arrays of arrays: each loop over its own.
        let rows = "        for (int i = 0; i < a.length; i++) {\n            int[] row = a[i];\n            for (int j = 0; j < row.length; j++) {\n                int v = row[j];\n                s += v;\n            }\n        }\n";
        let want_rows = "        for (int[] row : a) {\n            for (int v : row) {\n                s += v;\n            }\n        }\n";
        assert_eq!(array_for_each(&m(rows)), m(want_rows));
        // The length named after the loop: its declaration stays (and the array's).
        let named = src.replace("        y();\n", "        y(length);\n");
        let out = array_for_each(&m(&named));
        assert!(out.contains("        int length = a.length;\n        for (int n : a) {\n"));
        // Left: `i` named again, the array or the length changed in the body, the read not
        // the first statement or of another index, another bound or step, a comment on a
        // line changed.
        for left in [
            src.replace("            s += n;\n", "            s += n + i;\n"),
            src.replace("            s += n;\n", "            a = b;\n"),
            src.replace("            s += n;\n", "            length--;\n"),
            src.replace("            // line 3\n", "            x();\n"),
            src.replace("a[i];", "a[i + 1];"),
            src.replace("a[i];", "b[i];"),
            src.replace("int length = a.length;", "int length = b.length;"),
            src.replace("i < length", "i <= length"),
            src.replace("; i++)", "; i += 2)"),
            src.replace("a[i];", "a[i]; // c"),
            src.replace("i++) {", "i++) { // c"),
            src.replace(
                "            s += n;\n",
                "            s += n; /* i\n            */\n",
            ),
        ] {
            assert_eq!(array_for_each(&m(&left)), m(&left), "{left}");
        }
    }

    #[test]
    fn for_loops_from_indexed_whiles() {
        use super::for_loops;
        let m = |body: &str| format!("    void f() {{\n{body}    }}\n");
        let src = "        int i = 0;\n        // line 3\n        while (i < n) {\n            x(i);\n            i++;\n            // line 5\n        }\n        y();\n";
        let want = "        // line 3\n        for (int i = 0; i < n; i++) {\n            x(i);\n            // line 5\n        }\n        y();\n";
        assert_eq!(for_loops(&m(src)), m(want));
        // Comments right before the step: before the `for`.
        let noted = src.replace(
            "            i++;\n",
            "            // line 4\n            i++;\n",
        );
        let want = want.replace("        for (", "        // line 4\n        for (");
        assert_eq!(for_loops(&m(&noted)), m(&want));
        // A scope's end stays in the body.
        let ends = src.replace(
            "            i++;\n",
            "            // end local v2\n            i++;\n",
        );
        let kept = "            x(i);\n            // end local v2\n";
        assert!(for_loops(&m(&ends)).contains(kept));
        // `i` named after the block declaring it, or in a later case: as before / left.
        let block = format!(
            "        if (a) {{\n{}        }}\n        int i = 1;\n        z(i);\n",
            src.lines()
                .map(|l| format!("    {l}\n"))
                .collect::<String>()
        );
        assert!(for_loops(&m(&block)).contains("            for (int i = 0; i < n; i++) {\n"));
        let cases = format!(
            "        switch (k) {{\n            case 1:\n{}            case 2:\n                z(i);\n        }}\n",
            src.lines()
                .map(|l| format!("        {l}\n"))
                .collect::<String>()
        );
        assert_eq!(for_loops(&m(&cases)), m(&cases));
        let braced = cases.replace(
            "            case 2:\n",
            "            case 2: {\n                y();\n            }\n            case 3:\n",
        );
        assert_eq!(for_loops(&m(&braced)), m(&braced));
        // `} else {` ends the block; another declaration after it names another `i`.
        let other = block.replace(
            "        }\n        int i = 1;",
            "        } else {\n            int i = 1;",
        );
        assert_ne!(other, block);
        assert!(for_loops(&m(&other)).contains("            for (int i = 0; i < n; i++) {\n"));
        // Each brace counted (not in literals or comments): `i` named after them, left;
        // so too after a block comment not closed in its line.
        let after = [
            "        y(() -> {\n            w();\n        });\n        z(i);\n",
            "        y(\"}\", '}');\n        z(i);\n",
            "        if (a) { // }\n            w();\n        }\n        z(i);\n",
            "        if (a) { if (b) {\n            w();\n        } }\n        z(i);\n",
            "        h(x /* it's */); z(i);\n",
            "        /* http://x */ z(i);\n",
            "        /* } */\n        z(i);\n",
            "        /*/ } */ z(i);\n",
            "        y(\"\\\"}\", \"\\\"\"); z(i);\n",
            "        /* x\n",
        ];
        for a in after {
            let l = src.replace("        y();\n", a);
            assert_ne!(l, src);
            assert_eq!(for_loops(&m(&l)), m(&l), "{a}");
        }
        // Named before the `}` closing the block, on its line: left; after it, as before.
        let closing = block.replace(
            "            y();\n        }\n",
            "            y();\n        z(i); }\n",
        );
        assert_ne!(closing, block);
        assert_eq!(for_loops(&m(&closing)), m(&closing));
        let past = block.replace(
            "        }\n        int i = 1;\n        z(i);\n",
            "        } else { int i = 1; z(i); }\n",
        );
        assert_ne!(past, block);
        assert!(for_loops(&m(&past)).contains("            for (int i = 0; i < n; i++) {\n"));
        // A label kept; a step by a number or a name from outside.
        let labeled = src.replace("while (", "C1: while (");
        assert!(for_loops(&m(&labeled)).contains("        C1: for (int i = 0; i < n; i++) {\n"));
        let by = src.replace("i++;", "i += step;");
        assert!(for_loops(&m(&by)).contains("for (int i = 0; i < n; i += step) {"));
        let by = src.replace("i++;", "i -= 2;");
        assert!(for_loops(&m(&by)).contains("for (int i = 0; i < n; i -= 2) {"));
        // A `continue` of another loop: the same.
        let inner = src.replace(
            "            x(i);\n",
            "            while (a) {\n                continue;\n            }\n            if (b) {\n                continue D;\n            }\n",
        );
        assert!(for_loops(&m(&inner)).contains("for (int i = 0;"));
        // Left: `i` named after the loop, changed in it, or stepped by a name it
        // declares; a `continue` of this loop; the step not last; no test of `i`.
        let left = [
            src.replace("        y();\n", "        y(i);\n"),
            src.replace("            x(i);\n", "            i = 3;\n"),
            src.replace("            x(i);\n", "            x(i--);\n"),
            src.replace("            x(i);\n", "            int step = 2;\n")
                .replace("i++;", "i += step;"),
            src.replace(
                "            x(i);\n",
                "            if (a) {\n                continue;\n            }\n",
            ),
            labeled.replace(
                "            x(i);\n",
                "            if (a) {\n                continue C1;\n            }\n",
            ),
            src.replace(
                "            i++;\n",
                "            i++;\n            x(i);\n",
            ),
            src.replace("while (i < n)", "while (j < n)"),
            src.replace("while (i < n)", "while (true)"),
            src.replace("int i = 0;", "final int i = 0;"),
            src.replace("i++;", "i *= 2;"),
            src.replace("i++;", "i += k();"),
            src.replace("        int i = 0;\n", "        int i = 0;\n        z();\n"),
        ];
        for l in left {
            assert_eq!(for_loops(&m(&l)), m(&l), "{l}");
        }
        // Two loops: each by its own declaration.
        let two = "        int i = 0;\n        while (i < n) {\n            i++;\n        }\n        int j = 0;\n        while (j < n) {\n            j++;\n        }\n";
        let want = "        for (int i = 0; i < n; i++) {\n        }\n        for (int j = 0; j < n; j++) {\n        }\n";
        assert_eq!(for_loops(&m(two)), m(want));
    }

    #[test]
    fn switch_breaks_leave_the_switch() {
        use super::switch_breaks;
        let m = |body: &str| format!("    void f() {{\n{body}    }}\n");
        let src = "        L0011: {\n            s = null;\n            switch (a) {\n                case 1: {\n                    s = \"1\";\n                    break L0011;\n                }\n                case 2: break L0011;\n            }\n        }\n        p(s);\n";
        let want = "        s = null;\n        switch (a) {\n            case 1: {\n                s = \"1\";\n                break;\n            }\n            case 2: break;\n        }\n        p(s);\n";
        assert_eq!(switch_breaks(&m(src)), m(want));
        // Statements after it, to the block's end: its default.
        let post = src.replace(
            "            }\n        }\n",
            "            }\n            q();\n        }\n",
        );
        assert_ne!(post, src);
        let want = "        s = null;\n        switch (a) {\n            case 1: {\n                s = \"1\";\n                break;\n            }\n            case 2: break;\n            default: {\n                q();\n                break;\n            }\n        }\n        p(s);\n";
        assert_eq!(switch_breaks(&m(&post)), m(want));
        // A jump ending them: no `break` after it.
        let ret = post.replace("            q();\n", "            return;\n");
        assert!(
            switch_breaks(&m(&ret))
                .contains("            default: {\n                return;\n            }\n")
        );
        // Ending in a block: no `break` where it surely ends so; left where not known.
        let tried = post.replace(
            "            q();\n",
            "            try {\n                return;\n            } catch (E e) {\n                break L0011;\n            }\n",
        );
        assert_ne!(tried, post);
        let out = switch_breaks(&m(&tried));
        assert!(out.contains("                } catch (E e) {\n                    break;\n                }\n            }\n        }\n"));
        let open = post.replace(
            "            q();\n",
            "            if (b) {\n                return;\n            }\n",
        );
        assert_ne!(open, post);
        let out = switch_breaks(&m(&open));
        assert!(
            out.contains("                }\n            }\n        }\n"),
            "{out}"
        );
        assert!(out.contains("default: {"));
        // A statement not surely completing normally (a loop's end, a statement's last
        // line): no `break` after it.
        let ends = [
            "            do {\n                x();\n            } while (true);\n",
            "            q(\n                \"x\");\n",
        ];
        for end in ends {
            let l = post.replace("            q();\n", end);
            assert_ne!(l, post);
            let out = switch_breaks(&m(&l));
            assert!(out.contains("default: {"), "{out}");
            assert!(!out.contains("break;\n            }\n        }\n"), "{out}");
        }
        // Blocks ending one after another: each `break` to one of them leaves.
        let two = "        L1: {\n            L2: {\n                switch (a) {\n                    case 0: break L1;\n                    case 1: break L2;\n                }\n            }\n        }\n";
        let want = "        switch (a) {\n            case 0: break;\n            case 1: break;\n        }\n";
        assert_eq!(switch_breaks(&m(two)), m(want));
        // Left: a `break` within a loop in a case, the block named by it kept.
        let looped = src.replace(
            "                case 2: break L0011;\n",
            "                case 2: {\n                    while (b) {\n                        break L0011;\n                    }\n                    break L0011;\n                }\n",
        );
        assert_ne!(looped, src);
        let out = switch_breaks(&m(&looped));
        assert!(out.contains("                        break L0011;\n"));
        assert!(out.contains("        L0011: {\n"));
        // No default where one is, the last case goes on, a `break;` leaves the switch,
        // or a `break;` is among the statements after.
        let left = [
            post.replace("case 2: break L0011;", "default: break L0011;"),
            post.replace("case 2: break L0011;", "case 2: x();"),
            post.replace("case 2: break L0011;", "case 2: break;"),
            post.replace("            q();\n", "            break;\n"),
            post.replace("            switch (a) {", "            M: switch (a) {"),
            post.replace("case 2: break L0011;", "case 2: if (c) break; else return;"),
            post.replace(
                "case 2: break L0011;",
                "case 2:\n                    if (b) {\n                        x();\n                    } else {\n                        return;\n                    }",
            ),
            post.replace("case 2: break L0011;", "case 2 -> x();"),
            post.replace("case 2: break L0011;", "case 2: default: return;"),
            post.replace(
                "case 2: break L0011;",
                "case 2: {\n                    if (o == new Object()) {\n                        break;\n                    }\n                    return;\n                }",
            ),
        ];
        for l in left {
            assert_ne!(l, post);
            let out = switch_breaks(&m(&l));
            assert!(!out.contains("default: {"), "{l}");
            assert!(out.contains("L0011: {"), "{l}");
        }
        // What the block declares, named after it: the block stays (its breaks bare).
        let declared = src
            .replace("            s = null;\n", "            int t = 0;\n")
            .replace("        p(s);\n", "        p(t);\n");
        let out = switch_breaks(&m(&declared));
        assert!(out.contains("        L0011: {\n"));
        assert!(out.contains("                    break;\n"));
        // A `break` with its `;` on another line, a label's block in a case, a name the
        // `switch` declares right in it, or a `default` not surely reached: as before.
        let split = post.replace("case 2: break L0011;", "case 2: {\n                    if (b) {\n                        break\n                        ;\n                    }\n                    return;\n                }");
        assert_ne!(split, post);
        assert!(!switch_breaks(&m(&split)).contains("default: {"));
        let block = post.replace(
            "case 2: break L0011;",
            "case 2: M: {\n                    return;\n                }",
        );
        assert_ne!(block, post);
        assert!(!switch_breaks(&m(&block)).contains("default: {"));
        let own = post.replace(
            "case 2: break L0011;",
            "case 2:\n                    int q = 1;\n                    return;",
        );
        assert_ne!(own, post);
        assert!(!switch_breaks(&m(&own)).contains("default: {"));
        let own = post.replace(
            "case 2: break L0011;",
            "case 2: int q = 1;\n                    return;",
        );
        assert_ne!(own, post);
        assert!(!switch_breaks(&m(&own)).contains("default: {"));
        for case in [
            "case 2: int q = 1; // c\n                    return;",
            "case 2: /* c */ int q = 1;\n                    return;",
            "case 2: int q /* c */ = 1;\n                    return;",
        ] {
            let own = post.replace("case 2: break L0011;", case);
            assert_ne!(own, post);
            assert!(!switch_breaks(&m(&own)).contains("default: {"), "{case}");
        }
        let own = post.replace(
            "case 2: break L0011;",
            "case \"a: b\": int q = 1;\n                    return;",
        );
        assert_ne!(own, post);
        assert!(!switch_breaks(&m(&own)).contains("default: {"));
        let ends = [
            "if (c) return; else return;",
            "while (true) x();",
            "M: throw e;",
            "if (c) {\n                return;\n            }\n            else return;",
        ];
        for end in ends {
            let l = post.replace("            q();\n", &format!("            {end}\n"));
            let out = switch_breaks(&m(&l));
            assert!(out.contains("default: {"), "{out}");
            assert!(!out.contains("break;\n            }\n        }\n"), "{out}");
        }
        let thrown = post.replace(
            "            q();\n",
            "            throw f(() -> {\n                x();\n            }\n            );\n",
        );
        let out = switch_breaks(&m(&thrown));
        assert!(!out.contains("break;\n            }\n        }\n"), "{out}");
        // Several names in one declaration (a `<` in a value too): the block stays.
        let less = src
            .replace(
                "            s = null;\n",
                "            boolean a = x < y, t = true;\n",
            )
            .replace("        p(s);\n", "        int t = 3;\n");
        assert!(switch_breaks(&m(&less)).contains("        L0011: {\n"));
        // A declaration with a comment after it, named after: the block stays.
        let noted = src
            .replace("            s = null;\n", "            int t = 0; // c\n")
            .replace("        p(s);\n", "        int t = 3;\n");
        assert_ne!(noted, src);
        assert!(switch_breaks(&m(&noted)).contains("        L0011: {\n"));
        let noted = src
            .replace(
                "            s = null;\n",
                "            int t /* c */ = 0;\n",
            )
            .replace("        p(s);\n", "        int t = 3;\n");
        assert_ne!(noted, src);
        assert!(switch_breaks(&m(&noted)).contains("        L0011: {\n"));
        // Several names in one declaration: the block stays.
        let several = src
            .replace("            s = null;\n", "            int a, t;\n")
            .replace("        p(s);\n", "        int a = 3;\n");
        assert!(switch_breaks(&m(&several)).contains("        L0011: {\n"));
    }

    #[test]
    fn one_break_after_an_if_leaving_a_case() {
        use super::switch_breaks;
        let m = |body: &str| format!("    void f() {{\n{body}    }}\n");
        let src = "        switch (i) {\n            case 0: {\n                if (b) {\n                    x();\n                    break;\n                }\n                y();\n                break;\n            }\n        }\n";
        let want = "        switch (i) {\n            case 0: {\n                if (b) {\n                    x();\n                } else {\n                    y();\n                }\n                break;\n            }\n        }\n";
        assert_eq!(switch_breaks(&m(src)), m(want));
        // A literal in its test, a comment's marks in it: the same.
        let lit = src.replace("if (b) {", "if (s.equals(\"//\")) {");
        assert_ne!(lit, src);
        assert!(switch_breaks(&m(&lit)).contains("                } else {\n"));
        // Nothing between: no `else`.
        let bare = src.replace("                y();\n", "");
        let want = "        switch (i) {\n            case 0: {\n                if (b) {\n                    x();\n                }\n                break;\n            }\n        }\n";
        assert_eq!(switch_breaks(&m(&bare)), m(want));
        // Two: the last first, then the one before around it.
        let two = src.replace(
            "                y();\n",
            "                if (c) {\n                    z();\n                    break;\n                }\n                y();\n",
        );
        let out = switch_breaks(&m(&two));
        assert!(out.contains("                } else {\n                    if (c) {\n                        z();\n                    } else {\n                        y();\n                    }\n                }\n                break;\n"), "{out}");
        // Nothing but the `break` in it: the `if` negated, around what follows; its
        // literals as written.
        let lit = src
            .replace("                    x();\n", "")
            .replace("if (b) {", "if (s.equals(\"a: b\") || c == 'x') {");
        let out = switch_breaks(&m(&lit));
        assert!(
            out.contains("                if (!(s.equals(\"a: b\") || c == 'x')) {\n"),
            "{out}"
        );
        let eq = src
            .replace("                    x();\n", "")
            .replace("if (b) {", "if (c == 'x') {");
        let out = switch_breaks(&m(&eq));
        assert!(out.contains("                if (c != 'x') {\n"), "{out}");
        let empty = src.replace(
            "                    x();\n",
            "                    // line 4\n",
        );
        let want = "        switch (i) {\n            case 0: {\n                // line 4\n                if (!b) {\n                    y();\n                }\n                break;\n            }\n        }\n";
        assert_eq!(switch_breaks(&m(&empty)), m(want));
        // Left: an `else`, a `break` of a loop, the case ending otherwise, a `break` not
        // the `if`'s last, a case's label before another block, nothing in either branch,
        // a comment after code on a line changed (not a literal on it).
        let left = [
            src.replace("                }\n                y();", "                } else {\n                    w();\n                }\n                y();"),
            src.replace("        switch (i) {\n", "        while (i) {\n").replace("            case 0: {\n", "            {\n"),
            src.replace("                y();\n                break;\n", "                y();\n                return;\n"),
            src.replace("                    x();\n                    break;\n", "                    break;\n                    x();\n"),
            src.replace("            case 0: {\n", "            case 0: M: {\n"),
            src.replace("                    x();\n", "").replace("                y();\n", ""),
            src.replace("                    break;\n                }\n", "                    break; // c\n                }\n"),
            src.replace("                    break;\n                }\n", "                    break;\n                } // c\n"),
        ];
        for l in left {
            assert_ne!(l, src);
            assert_eq!(switch_breaks(&m(&l)), m(&l), "{l}");
        }
    }

    #[test]
    fn code_without_literals_or_comments() {
        use super::code_of;
        let f = |l: &str| code_of(l);
        // Escapes within literals do not close them.
        assert_eq!(f(r"x('\'', i)").as_deref(), Some("x('__', i)"));
        assert_eq!(
            f(r#"y("\\\"}"); z(i);"#).as_deref(),
            Some(r#"y("_____"); z(i);"#)
        );
        // A block comment's end: `*/` after its `/*` (not `/*/`), stars before it too.
        assert_eq!(f("a /*/ } */ b").as_deref(), Some("a   b"));
        assert_eq!(f("a /* x **/ b").as_deref(), Some("a   b"));
        assert_eq!(f("a /**/b").as_deref(), Some("a  b"));
        assert_eq!(f("a / b // } c").as_deref(), Some("a / b "));
        assert_eq!(f(r#"u("//", '}')"#).as_deref(), Some(r#"u("__", '_')"#));
        // Not closed in the line.
        assert_eq!(f("a /* b"), None);
        assert_eq!(f("\"a"), None);
        assert_eq!(f(r"'\"), None);
    }

    #[test]
    fn compound_assignments() {
        let f = |l: &str| compound_assigns(&format!("        {l}\n"));
        let w = |l: &str| format!("        {l}\n");
        for (from, to) in [
            ("n = n + (len + 5);", "n += len + 5;"),
            ("n = n + len * 5;", "n += len * 5;"),
            ("i = i >>> 7;", "i >>>= 7;"),
            ("a = a - 2;", "a -= 2;"),
            ("a = a - -2;", "a -= -2;"),
            ("z = z & a == b;", "z &= a == b;"),
            ("x = x * (c ? 1 : 2);", "x *= c ? 1 : 2;"),
            ("i = i + 1;", "i++;"),
            ("j = j + 1L;", "j++;"),
            ("i = i - 1;", "i--;"),
            ("this.x = this.x + 1;", "this.x++;"),
            ("this.a.f = this.a.f + n;", "this.a.f += n;"),
            ("C.f = C.f | 4;", "C.f |= 4;"),
            ("s = s + \"a = b\";", "s += \"a = b\";"),
            ("d = d + 1.0d;", "d += 1.0d;"),
            ("i = i + -1;", "i += -1;"),
        ] {
            assert_eq!(f(from), w(to), "{from}");
        }
        // Kept: what groups otherwise, another variable, no arithmetic, not a statement.
        for l in [
            "n = n + len + 5;",
            "n = n - a - b;",
            "n = n * a + b;",
            "n = n << a + b == c;",
            "n = n + (a) - (b);",
            "n = n == m;",
            "z = z && y;",
            "n = m + n;",
            "n = nm + 1;",
            "this.x = this.x.y + 1;",
            "a[i] = a[i] + 1;",
            "o.g().f = o.g().f + 1;",
            "int n = n + 1;",
            "L: n = n + 1;",
            "n = n + 1",
            "n = n +;",
            "n = n + ();",
        ] {
            assert_eq!(f(l), w(l), "{l}");
        }
        // Of a variable whose type the text tells, only an operation it takes as it is.
        let method =
            |decl: &str, l: &str| format!("    void m() {{\n        {decl}\n        {l}\n    }}\n");
        for (decl, from, to) in [
            ("long j = 0L;", "j = j + 1;", "j++;"),
            ("int x = 0;", "x = x << 1L;", "x <<= 1L;"),
            ("float v = 0.0f;", "v = v * 2;", "v *= 2;"),
            ("Integer n = null;", "n = n + 1;", "n++;"),
        ] {
            assert_eq!(
                compound_assigns(&method(decl, from)),
                method(decl, to),
                "{from}"
            );
        }
        for (decl, l) in [
            ("byte b = 0;", "b = b + 1;"),
            ("char c = 'a';", "c = c + 1;"),
            ("int x = 0;", "x = x + 1.5d;"),
            ("int x = 0;", "x = x * 2L;"),
            ("float v = 0.0f;", "v = v + 1.0d;"),
        ] {
            assert_eq!(compound_assigns(&method(decl, l)), method(decl, l), "{l}");
        }
        // A parameter's type, its annotations off; a variable's, an operand's, a boxed
        // number's; a declaration in a block closed since not one.
        let in_method = |head: &str, body: &[&str]| {
            let mut t = format!("    void m({head}) {{\n");
            for l in body {
                t.push_str(&format!("        {l}\n"));
            }
            t + "    }\n"
        };
        for (head, body, to) in [
            ("int x, int y", &["x = x + y;"][..], &["x += y;"][..]),
            ("int x, long y", &["y = y + x;"], &["y += x;"]),
            ("String s", &["s = s + 1;"], &["s += 1;"]),
            ("Integer n", &["n = n - 1;"], &["n--;"]),
            (
                "long y",
                &["int x = 0;", "x = x + (int) y;"],
                &["int x = 0;", "x += (int) y;"],
            ),
            (
                "long y",
                &["int x = 0;", "x = x ^ ((int) (y ^ (y >>> 32)));"],
                &["int x = 0;", "x ^= (int) (y ^ (y >>> 32));"],
            ),
            ("float v", &["v = v * 1e-10f;"], &["v *= 1e-10f;"]),
            (
                "long y",
                &["int x = 0;", "x = x + (int) a[(int) y];"],
                &["int x = 0;", "x += (int) a[(int) y];"],
            ),
            (
                "",
                &["{", "    byte z = 0;", "}", "z = z + 1;"],
                &["{", "    byte z = 0;", "}", "z++;"],
            ),
        ] {
            assert_eq!(
                compound_assigns(&in_method(head, body)),
                in_method(head, to),
                "{body:?}"
            );
        }
        for (head, body) in [
            ("@Nullable byte z", &["z = z + 1;"][..]),
            ("Byte b", &["b = b + 1;"]),
            ("Short s", &["s = s - 1;"]),
            ("Character c", &["c = c + 1;"]),
            ("long y", &["int x = 0;", "x = x | y;"]),
            ("long y", &["int x = 0;", "x = x + (long) y;"]),
            ("int y", &["int x = 0;", "x = x + 1L * y;"]),
            ("int y", &["int x = 0;", "x = x + (y * 2L);"]),
            ("Long y", &["int x = 0;", "x = x + y;"]),
            ("double d", &["float v = 0.0f;", "v = v * d;"]),
            ("@A(x = 1) byte z", &["z = z + 1;"]),
            ("@A(\")\") byte z", &["z = z + 1;"]),
            ("@A(\", \") int q, byte z", &["z = z + 1;"]),
            ("long y", &["int x = 0;", "L0: {", "    x = x + y;", "}"]),
            (
                "",
                &[
                    "byte b = 0;",
                    "case 1: {",
                    "    {",
                    "        b = b + 1;",
                    "    }",
                    "}",
                ],
            ),
            ("long[] a", &["int x = 0;", "x = x + a[0];"]),
            (
                "int k",
                &[
                    "byte b = 0;",
                    "L0: for (int i = 0; i < k; i++) {",
                    "    b = b + 1;",
                    "}",
                ],
            ),
            (
                "",
                &[
                    "byte b = 0;",
                    "L0: while ((k = f()) > 0) {",
                    "    b = b + 1;",
                    "}",
                ],
            ),
            (
                "int k",
                &["byte b = 0;", "L0: switch (k) {", "    b = b + 1;", "}"],
            ),
            ("float f", &["int x = 0;", "x = x + (long) f;"]),
            (
                "int k",
                &[
                    "switch (k) {",
                    "    case 1:",
                    "        byte b = 0;",
                    "    case 2:",
                    "        b = b + 1;",
                    "}",
                ],
            ),
        ] {
            assert_eq!(
                compound_assigns(&in_method(head, body)),
                in_method(head, body),
                "{body:?}"
            );
        }
        // Each line on its own, the last without a line end.
        assert_eq!(
            compound_assigns("    i = i + 2;\n    j = k;\n    j = j * 3;"),
            "    i += 2;\n    j = k;\n    j *= 3;"
        );
    }

    #[test]
    fn loop_places() {
        let mut out = "a\nb\nc\n".to_string();
        let mut loops = HashMap::from([(1, 0), (2, 2), (3, 4)]);
        // Cut: those from there on forgotten.
        cut_at(&mut out, &mut loops, 2);
        assert_eq!(out, "a\n");
        assert_eq!(loops, HashMap::from([(1, 0)]));
        // Rewritten: the loop given there again, the others after forgotten.
        let mut out = "a\nb\nc\n".to_string();
        let mut loops = HashMap::from([(1, 0), (2, 2), (3, 4)]);
        rewrite_at(&mut out, &mut loops, 2, "B\n", Some(2));
        assert_eq!(out, "a\nB\n");
        assert_eq!(loops, HashMap::from([(1, 0), (2, 2)]));
        // A block's lines written 4 spaces less: each loop moved back by the spaces
        // taken off before it; one not at a line's start, or before the block, dropped.
        let code = "    x();\n    C1: while (true) {\n        y();\n    }\n";
        let body = 10;
        let at = body + code.find("    C1").unwrap();
        let loops = HashMap::from([(1, at), (2, at + 1), (3, 3)]);
        let moved = flattened_loops(&loops, code, body, 4);
        assert_eq!(moved, [(1, 4 + "x();\n".len())]);
    }

    #[test]
    fn last_loops() {
        let ind = "    ";
        let out = "L: {\n    x();\n    C1: while (true) {\n        if (a) break L;\n    }\n";
        let at = out.find("    C1:").unwrap();
        let loops = |at: usize| vec![(1, "C1".to_string(), at)];
        // The loop ending the text, after other code.
        assert_eq!(last_loop_in(out, &loops(at), 0, ind), Some((1, at)));
        // Not from mid-line, not before `from`, not another label's head.
        assert_eq!(last_loop_in(out, &loops(at + 4), 0, ind), None);
        assert_eq!(last_loop_in(out, &loops(at), at + 1, ind), None);
        assert_eq!(
            last_loop_in(out, &[(2, "C2".to_string(), at)], 0, ind),
            None
        );
        // Code after it, or a line of its own indent within: not the end.
        let after = format!("{out}    y();\n");
        assert_eq!(last_loop_in(&after, &loops(at), 0, ind), None);
        let two = out.replace(
            "        if (a) break L;\n",
            "    }\n    D: while (true) {\n",
        );
        assert_eq!(last_loop_in(&two, &loops(at), 0, ind), None);
        // A stale place after the live one passed over (the latest looked at first); of
        // one place, the higher head (the same each run).
        let both = vec![(1, "C1".to_string(), at), (1, "C1".to_string(), at + 4)];
        assert_eq!(last_loop_in(out, &both, 0, ind), Some((1, at)));
        let bare = out.replace("C1: ", "");
        let same = vec![(3, "C3".to_string(), at), (5, "C5".to_string(), at)];
        assert_eq!(last_loop_in(&bare, &same, 0, ind), Some((5, at)));
        // One line, no text, a label another's start, a place at a block's end.
        assert_eq!(
            last_loop_in("    C1: while (true) {\n", &loops(0), 0, ind),
            None
        );
        assert_eq!(last_loop_in("", &loops(0), 0, ind), None);
        let ten = out.replace("C1: ", "C10: ");
        assert_eq!(last_loop_in(&ten, &loops(at), 0, ind), None);
        let end = out.rfind("    }").unwrap();
        assert_eq!(last_loop_in(out, &loops(end), 0, ind), None);
        let bare = out.replace("C1: ", "");
        let same = vec![(3, "C3".to_string(), at), (5, "C5".to_string(), at)];
        assert_eq!(last_loop_in(&bare, &same, 0, ind), Some((5, at)));
    }

    #[test]
    fn unlabeled_jumps() {
        let m = |b: &[&str]| {
            format!(
                "    void m() {{\n{}    }}\n",
                b.iter()
                    .map(|l| format!("        {l}\n"))
                    .collect::<String>()
            )
        };
        // The innermost loop's: bare, its label taken away.
        assert_eq!(
            unlabel_jumps(&m(&[
                "C0001: while (true) {",
                "    if (a) break C0001;",
                "    if (b) {",
                "        continue C0001;",
                "    }",
                "    C0002: break C0001;",
                "}"
            ])),
            m(&[
                "while (true) {",
                "    if (a) break;",
                "    if (b) {",
                "        continue;",
                "    }",
                "    C0002: break;",
                "}"
            ])
        );
        // A loop with two labels (either named; the one no jump names any more gone), a
        // break past a labeled switch kept named.
        assert_eq!(
            unlabel_jumps(&m(&[
                "L0: C0001: do {",
                "    if (a) continue L0;",
                "    if (b) break C0001;",
                "    S0: switch (k) {",
                "        case 1: {",
                "            break C0001;",
                "        }",
                "    }",
                "} while (c);"
            ])),
            m(&[
                "C0001: do {",
                "    if (a) continue;",
                "    if (b) break;",
                "    S0: switch (k) {",
                "        case 1: {",
                "            break C0001;",
                "        }",
                "    }",
                "} while (c);"
            ])
        );
        // An outer loop's, a block's, past a switch (for a break), or not ending the
        // line: kept with its label.
        for body in [
            &[
                "C0001: while (a) {",
                "    for (;;) {",
                "        break C0001;",
                "    }",
                "}",
            ][..],
            &[
                "while (a) {",
                "    L0002: {",
                "        break L0002;",
                "    }",
                "}",
            ],
            &[
                "C0001: do {",
                "    switch (x) {",
                "        case 1:",
                "            break C0001;",
                "    }",
                "} while (a);",
            ],
            &["C0001: while (a) {", "    x = y; break C0001;", "}"],
        ] {
            assert_eq!(unlabel_jumps(&m(body)), m(body), "{body:?}");
        }
        // A continue past a switch: the loop's; a loop after a closed inner one.
        assert_eq!(
            unlabel_jumps(&m(&[
                "C0001: while (a) {",
                "    switch (x) {",
                "        case 1:",
                "            continue C0001;",
                "    }",
                "    while (b) {",
                "    }",
                "    break C0001;",
                "}"
            ])),
            m(&[
                "while (a) {",
                "    switch (x) {",
                "        case 1:",
                "            continue;",
                "    }",
                "    while (b) {",
                "    }",
                "    break;",
                "}"
            ])
        );
        // Named in a string only: a label named nowhere, taken away.
        assert_eq!(
            unlabel_jumps(&m(&[
                "C0001: while (a) {",
                "    if (b) f(\"break C0001;\");",
                "}"
            ])),
            m(&["while (a) {", "    if (b) f(\"break C0001;\");", "}"])
        );
        // A do loop's own; past a loop whose test holds `: ` in a string, the outer kept.
        assert_eq!(
            unlabel_jumps(&m(&[
                "C0001: do {",
                "    if (a) break C0001;",
                "} while (b);"
            ])),
            m(&["do {", "    if (a) break;", "} while (b);"])
        );
        let body = [
            "C0001: while (a) {",
            "    while (f(\": \")) {",
            "        break C0001;",
            "    }",
            "}",
        ];
        assert_eq!(unlabel_jumps(&m(&body)), m(&body));
        // Two labels on a loop: either names it; the one no jump names goes.
        assert_eq!(
            unlabel_jumps(&m(&[
                "C0001: while (a) {",
                "    L0002: C0003: for (;;) {",
                "        if (b) break C0001;",
                "        if (c) continue C0003;",
                "        break L0002;",
                "    }",
                "}"
            ])),
            m(&[
                "C0001: while (a) {",
                "    for (;;) {",
                "        if (b) break C0001;",
                "        if (c) continue;",
                "        break;",
                "    }",
                "}"
            ])
        );
        // A label named in a jump still: kept; one named nowhere: taken away.
        assert_eq!(
            unlabel_jumps(&m(&[
                "C0001: while (a) {",
                "    C0002: for (;;) {",
                "        break C0001;",
                "    }",
                "}"
            ])),
            m(&[
                "C0001: while (a) {",
                "    for (;;) {",
                "        break C0001;",
                "    }",
                "}"
            ])
        );
    }

    #[test]
    fn literals() {
        for e in [
            "1",
            "-2L",
            "0x1f",
            "1.5f",
            "'c'",
            "'\\''",
            "\"a, b\"",
            "\"\"",
            "true",
            "null",
            "100000 /* 0x186a0 */",
        ] {
            assert!(literal(e), "{e}");
        }
        for e in [
            "x",
            "a.b",
            "f()",
            "1 + 2",
            "\"a\" + b",
            "'a' + 'b'",
            "-x",
            "c[0]",
            "1 /* a */ + b",
            "\"a\\\\\" + x + \"b\"",
            "'a' + x + 'b'",
            "\"a",
        ] {
            assert!(!literal(e), "{e}");
        }
    }

    #[test]
    fn return_types() {
        let lines: Vec<String> = [
            "    public static <T> T[] m(int i) throws E {",
            "        if (c) {",
            "            x = 1;",
            "        }",
            "        Runnable r = () -> {",
            "            y = 2;",
            "        };",
            "    }",
        ]
        .iter()
        .map(|l| l.to_string())
        .collect();
        assert_eq!(return_type(&lines, 2), Some("public static <T> T[]"));
        assert_eq!(return_type(&lines, 5), None);
        assert_eq!(return_type(&lines, 0), None);
        let lines: Vec<String> = [
            "    int m() {",
            "        Object o = new Object() {",
            "            x = 1;",
        ]
        .iter()
        .map(|l| l.to_string())
        .collect();
        assert_eq!(return_type(&lines, 2), Some("int"));
        // Past a labeled loop's head, an annotation's value in the header; not past a
        // label's block.
        let lines: Vec<String> = [
            "    long m(@A(x = 1) int k) {",
            "        L0: for (int i = 0; i < k; i++) {",
            "            x = 1;",
            "            L1: {",
            "                y = 2;",
        ]
        .iter()
        .map(|l| l.to_string())
        .collect();
        assert_eq!(return_type(&lines, 2), Some("long"));
        assert_eq!(return_type(&lines, 4), None);
        assert_eq!(method_head_through(&lines, 4), Some(0));
        // Past labeled heads of every kind; a case's block no statement's.
        for head in [
            "L0: synchronized (o) {",
            "L0: L1: do {",
            "L0:  try {",
            "L0: while ((k = f()) > 0) {",
        ] {
            let lines: Vec<String> = [
                "    int m() {",
                &format!("        {head}"),
                "            x = 1;",
            ]
            .iter()
            .map(|l| l.to_string())
            .collect();
            assert_eq!(return_type(&lines, 2), Some("int"), "{head}");
        }
        for head in ["default: {", "case 1: {", "L0: {"] {
            let lines: Vec<String> = [
                "    int m() {",
                &format!("        {head}"),
                "            x = 1;",
            ]
            .iter()
            .map(|l| l.to_string())
            .collect();
            assert_eq!(return_type(&lines, 2), None, "{head}");
            assert_eq!(method_head_through(&lines, 2), Some(0), "{head}");
        }
    }

    #[test]
    fn labels() {
        for t in ["L0006:", "loop:"] {
            assert!(label_line(t), "{t}");
        }
        for t in ["default:", "case 1:", "x = a ? b :", "L0006: {"] {
            assert!(!label_line(t), "{t}");
        }
    }

    #[test]
    fn calls() {
        for e in ["f()", "a.b(c)", "new T(1, 2)", "this.<T>f(x)", "a.b().c()"] {
            assert!(call(e), "{e}");
        }
        for e in [
            "(T) f()",
            "!f()",
            "a + f()",
            "c ? f() : g()",
            "x",
            "a[f()]",
            "\"s\".trim()",
            "() -> f()",
            "a)(b()",
        ] {
            assert!(!call(e), "{e}");
        }
    }

    #[test]
    fn declarations() {
        for d in [
            "int x;",
            "int x = g();",
            "final java.lang.String s = t;",
            "java.util.Map<K, V> m;",
            "int[] a = b;",
            "T t;",
        ] {
            assert!(declares(d), "{d}");
        }
        for n in [
            "return x;",
            "x = y;",
            "a.b(c, d);",
            "throw e;",
            "i++;",
            "x.y = z;",
            "new A();",
            "return a = b;",
            "a.f(x) b;",
            "int x",
        ] {
            assert!(!declares(n), "{n}");
        }
    }

    #[test]
    fn folded_booleans() {
        // Negated: brackets and `!` taken off, `==`/`!=` turned, an order kept.
        assert_eq!(negated("!(a > 3.0f)"), "a > 3.0f");
        assert_eq!(negated("c != 1.0f"), "c == 1.0f");
        assert_eq!(negated("f(a == b) == c"), "f(a == b) != c");
        assert_eq!(negated("a < b"), "!(a < b)");
        assert_eq!(negated("!x.y()"), "x.y()");
        assert_eq!(negated("x"), "!x");
        assert_eq!(negated("a && b"), "!(a && b)");
        assert_eq!(negated("!(a) && (b)"), "!(!(a) && (b))");
        // Brackets around a whole argument, value assigned or returned left out; those
        // of casts, groups within a value and lambda parameters kept.
        // Within a block comment over lines: as it is.
        assert_eq!(
            bare_values("    /* x\n    f((a ? 1 : 0));\n    */\n    f((a ? 1 : 0));\n"),
            "    /* x\n    f((a ? 1 : 0));\n    */\n    f(a ? 1 : 0);\n"
        );
        let b = |l: &str| bare_line(l);
        assert_eq!(b("f((a ? 1 : 0));").as_deref(), Some("f(a ? 1 : 0);"));
        assert_eq!(
            b("f(x, (a ? 1 : 0), y);").as_deref(),
            Some("f(x, a ? 1 : 0, y);")
        );
        assert_eq!(b("f(((a + b)));").as_deref(), Some("f(a + b);"));
        assert_eq!(b("x = (a ? b : c);").as_deref(), Some("x = a ? b : c;"));
        assert_eq!(
            b("x += (a ? 1 : 0);\n").as_deref(),
            Some("x += a ? 1 : 0;\n")
        );
        assert_eq!(
            b("    return (a ? b : c);").as_deref(),
            Some("    return a ? b : c;")
        );
        assert_eq!(
            b("return (a ? b : c);").as_deref(),
            Some("return a ? b : c;")
        );
        assert_eq!(b("x.return (a);"), None);
        assert_eq!(b("f((T) x);"), None);
        assert_eq!(b("f((a) - b, c);"), None);
        assert_eq!(b("x == (a ? b : c);"), None);
        assert_eq!(b("x <= (y);"), None);
        assert_eq!(b("x = (a) + (b);"), None);
        assert_eq!(b("if ((a = b) != null) {"), None);
        assert_eq!(b("x = (T) (a ? b : c);"), None);
        assert_eq!(b("f(a * (b + c));"), None);
        assert_eq!(b("f(\"(\", (a));").as_deref(), Some("f(\"(\", a);"));
        assert_eq!(b("f(')', (a));").as_deref(), Some("f(')', a);"));
        assert_eq!(b("f((a)); // g((b));").as_deref(), Some("f(a); // g((b));"));
        assert_eq!(b("f(());"), None);
        assert_eq!(b("f(\"(a)\");"), None);
        assert_eq!(b("f(\"\\\"\", (a));").as_deref(), Some("f(\"\\\"\", a);"));
        assert_eq!(b("f(\"open);"), None);
        // Booleans joined by `&` or `|`, all but the first read with no effect: by `&&`
        // or `||`, negated by De Morgan's laws.
        let fields = PlainFields {
            own: ["a", "b", "v"].map(String::from).into(),
            volatile: ["v", "s"].map(String::from).into(),
        };
        let l = |c: &str| logical_test(c, &fields);
        // A volatile field's read, or one of a field `this` does not declare: not skipped.
        assert_eq!(l("a & this.v"), None);
        assert_eq!(l("a & s"), None);
        assert_eq!(l("a & this.z"), None);
        assert_eq!(l("this.v & a").as_deref(), Some("this.v && a"));
        assert_eq!(l("this.a & this.b").as_deref(), Some("this.a && this.b"));
        assert_eq!(
            l("!(this.a & this.b)").as_deref(),
            Some("!this.a || !this.b")
        );
        assert_eq!(l("a | b").as_deref(), Some("a || b"));
        assert_eq!(l("!(a | b)").as_deref(), Some("!a && !b"));
        assert_eq!(l("a | b > 2").as_deref(), Some("a || b > 2"));
        assert_eq!(
            l("f() & !x & (y == 3)").as_deref(),
            Some("f() && !x && (y == 3)")
        );
        assert_eq!(l("!(a & b != c)").as_deref(), Some("!a || b == c"));
        // A part that may do or throw something, skipped where it was not: as it was.
        assert_eq!(l("this.a & f()"), None);
        assert_eq!(l("a & b.c"), None);
        assert_eq!(l("a & x / y > 2"), None);
        // `&` binding tighter than `|`: a part of it, the first; looser operators, or no
        // `&` or `|` at the top: as it was.
        assert_eq!(l("a & b | c").as_deref(), Some("a & b || c"));
        assert_eq!(l("a | b & c"), None);
        assert_eq!(l("a & b ^ c"), None);
        assert_eq!(l("a ^ b & c"), None);
        // A `&` in brackets: in its part.
        assert_eq!(l("(a & b) & c").as_deref(), Some("(a & b) && c"));
        assert_eq!(l("f(a & b) | c").as_deref(), Some("f(a & b) || c"));
        assert_eq!(l("a ? b : c & d"), None);
        assert_eq!(l("(x & 1) != 0"), None);
        assert_eq!(l("a && b"), None);
        assert_eq!(l("a ^ b"), None);
        let f = |t: &str| logical_tests(t, &fields);
        // Within a block comment over lines: as it is.
        assert_eq!(
            f("        /* a\n        if (a & b) {\n        */ if (a & b) {\n"),
            "        /* a\n        if (a & b) {\n        */ if (a & b) {\n"
        );
        assert_eq!(
            f("        /* a */\n        if (a & b) {\n"),
            "        /* a */\n        if (a && b) {\n"
        );
        assert_eq!(
            f("        f(\"/*\");\n        if (a & b) {\n"),
            "        f(\"/*\");\n        if (a && b) {\n"
        );
        assert_eq!(
            f("        // /*\n        if (a & b) {\n"),
            "        // /*\n        if (a && b) {\n"
        );
        assert_eq!(
            f("        if (!(this.a & this.b)) {\n"),
            "        if (!this.a || !this.b) {\n"
        );
        assert_eq!(f("    } while (a | b);\n"), "    } while (a || b);\n");
        assert_eq!(
            f("        } else if (a & b) {\n"),
            "        } else if (a && b) {\n"
        );
        assert_eq!(f("        z = a & b;\n"), "        z = a & b;\n");
        let label = |pre: &str, a: &str, b: &str, ret: &str| {
            format!(
                "    boolean f() {{\n        boolean z;\n        L0: {{\n{pre}            \
                 if (c != 1.0f) {{\n                z = {a};\n                break L0;\n            \
                 }}\n            z = {b};\n        }}\n{ret}    }}\n"
            )
        };
        // The test, or its negation, returned.
        let r = "        return z;\n";
        assert_eq!(
            fold_booleans(&label("", "false", "true", r)),
            "    boolean f() {\n        return c == 1.0f;\n    }\n"
        );
        assert_eq!(
            fold_booleans(&label(
                "            // line 3\n            d = g();\n",
                "true",
                "false",
                r
            )),
            "    boolean f() {\n        // line 3\n        d = g();\n        return c != 1.0f;\n    }\n"
        );
        // Used again: assigned, not returned.
        let used = "        h(z);\n        return z;\n";
        assert_eq!(
            fold_booleans(&label("", "false", "true", used)),
            "    boolean f() {\n        boolean z;\n        z = c == 1.0f;\n        h(z);\n        return z;\n    }\n"
        );
        // The block holding one folded, folded in turn when it now ends as one.
        let nested = "        L1: {\n            if (d) {\n                y = false;\n                break L1;\n            }\n            L0: {\n                if (true) {\n                    y = true;\n                    break L0;\n                }\n                y = false;\n            }\n        }\n";
        assert_eq!(fold_booleans(nested), "        y = !d;\n");
        // An empty line between: the same.
        let spaced = nested.replacen("        L1: {\n", "        L1: {\n\n", 1);
        assert_eq!(fold_booleans(&spaced), "\n        y = !d;\n");
        // Not two booleans, or the label left from elsewhere too: kept.
        for t in [
            label("", "x", "true", r),
            label("", "true", "true", r),
            label("            if (q) break L0;\n", "false", "true", r),
            label("        e();\n", "false", "true", r),
            // A declaration of the block's own would reach past it.
            label("            int x = g();\n", "false", "true", r),
            label("            java.util.Map<K, V> m;\n", "false", "true", r),
        ] {
            assert_eq!(fold_booleans(&t), t);
        }
        // `^ true` flipped where it takes all on its left.
        let x = |e: &str| format!("        z = {e} ^ true;\n");
        assert_eq!(fold_booleans(&x("v")), "        z = !v;\n");
        assert_eq!(fold_booleans(&x("a ^ b")), "        z = !(a ^ b);\n");
        assert_eq!(fold_booleans(&x("a == b")), "        z = !(a == b);\n");
        assert_eq!(fold_booleans(&x("a | b")), x("a | b"));
        assert_eq!(
            fold_booleans("        return v ^ true;\n"),
            "        return !v;\n"
        );
        // Returned once assigned: only a boolean nothing else uses.
        let ret = |decl: &str, more: &str| {
            format!("        {decl} z;\n        z = e();\n{more}        return z;\n")
        };
        assert_eq!(fold_booleans(&ret("boolean", "")), "        return e();\n");
        let after = "        z = e();\n        return z;\n        boolean z;\n".to_string();
        let used =
            "        boolean z;\n        h(z);\n        z = e();\n        return z;\n".to_string();
        let inner = "        boolean z;\n            z = e();\n        return z;\n".to_string();
        for t in [
            ret("int", ""),
            ret("boolean", "        // line 4\n"),
            after,
            used,
            inner,
        ] {
            assert_eq!(fold_booleans(&t), t);
        }
        // The test's branch not leaving the block, or two variables: kept.
        for t in [
            "        L0: {\n            if (q) break L0;\n            if (c) {\n                z = false;\n                h();\n            }\n            z = true;\n        }\n",
            "        L0: {\n            if (c) {\n                y = false;\n                break L0;\n            }\n            z = true;\n        }\n",
        ] {
            assert_eq!(fold_booleans(t), t);
        }
    }

    #[test]
    fn compared_tests() {
        let c = |t: &str| compared_test(t);
        // cmpl: a NaN gives -1.
        let l = "(x > 1.0f ? 1 : x == 1.0f ? 0 : -1)";
        assert_eq!(
            c(&format!("if ({l} != 0)")).as_deref(),
            Some("if (x != 1.0f)")
        );
        assert_eq!(
            c(&format!("if ({l} == 0)")).as_deref(),
            Some("if (x == 1.0f)")
        );
        assert_eq!(
            c(&format!("if ({l} > 0)")).as_deref(),
            Some("if (x > 1.0f)")
        );
        assert_eq!(
            c(&format!("if ({l} >= 0)")).as_deref(),
            Some("if (x >= 1.0f)")
        );
        assert_eq!(
            c(&format!("if ({l} < 0)")).as_deref(),
            Some("if (!(x >= 1.0f))")
        );
        assert_eq!(
            c(&format!("if ({l} <= 0)")).as_deref(),
            Some("if (!(x > 1.0f))")
        );
        // cmpg: a NaN gives 1.
        let g = "(a.b() < -2.0d ? -1 : a.b() == -2.0d ? 0 : 1)";
        assert_eq!(
            c(&format!("if ({g} > 0)")).as_deref(),
            Some("if (!(a.b() <= -2.0d))")
        );
        assert_eq!(
            c(&format!("if ({g} >= 0)")).as_deref(),
            Some("if (!(a.b() < -2.0d))")
        );
        assert_eq!(
            c(&format!("if ({g} < 0)")).as_deref(),
            Some("if (a.b() < -2.0d)")
        );
        assert_eq!(
            c(&format!("if ({g} != 0)")).as_deref(),
            Some("if (a.b() != -2.0d)")
        );
        // Longs.
        assert_eq!(
            c("if (java.lang.Long.compare(f(a, b), c ? d : e) <= 0)").as_deref(),
            Some("if (f(a, b) <= (c ? d : e))")
        );
        assert_eq!(
            c("if (java.lang.Long.compare(a + 1, b) > 0)").as_deref(),
            Some("if (a + 1 > b)")
        );
        // Others stay: what follows the call or the brackets is not theirs.
        assert_eq!(c("if (java.lang.Long.compare(a, b) * dir() < 0)"), None);
        assert_eq!(c("if (java.lang.Long.compare(a, b) - g(c) < 0)"), None);
        assert_eq!(
            c("if ((k) + (u > v ? 1 : k) + (u == v ? 0 : -1) != 0)"),
            None
        );
        assert_eq!(c("if (x > 0)"), None);
        assert_eq!(c("if (f(x > y) ? 1 : f(x == y) ? 0 : -1 < 0)"), None);
        assert!(!balanced("(a]") && !balanced(")(") && balanced("f(a[1], {b})"));
        assert_eq!(c("if ((x > 1 ? 1 : y == 1 ? 0 : -1) != 0)"), None);
        assert_eq!(c(&format!("if ({l} != 1)")), None);
        // Brackets: not around an operand of the same operator on its right but `&`, `|`.
        assert!(bare_between("a + b", None, Some("+")));
        assert!(!bare_between("a + b", Some("+"), None));
        assert!(bare_between("a | b", Some("|"), None));
        assert!(!bare_between("a + b", Some("*"), Some("+")));
        assert!(!bare_between("a + b", None, Some("*")));
        assert!(!bare_between("a * b", None, Some("+")));
        assert!(bare_between("a - b * c", Some("<"), None));
        assert!(!bare_between("a << b", Some("<"), None));
        assert!(!bare_between("a + b", Some("-"), None));
        assert!(!bare_between("a - b + c", None, Some("+")));
        // Even on both sides: the left one takes it.
        assert!(!bare_between("a + b", Some("+"), Some("+")));
        // An assignment keeps its brackets.
        assert!(!bare_between("a = b + c", Some("<"), None));
        assert_eq!(
            c("if (java.lang.Long.compare(x = y, b) < 0)").as_deref(),
            Some("if ((x = y) < b)")
        );
        assert!(bare_between("a | b", Some("|"), Some("|")));
        // Not other operators chained.
        assert!(!bare_between("a - b", None, Some("-")));
        assert!(!bare_between("a / b", None, Some("/")));
    }

    #[test]
    fn variable_names() {
        // By type.
        assert_eq!(name_for_type("int"), "i");
        assert_eq!(name_for_type("long"), "j");
        assert_eq!(name_for_type("boolean"), "z");
        assert_eq!(name_for_type("int[][]"), "iArr");
        assert_eq!(name_for_type("java.lang.String"), "str");
        assert_eq!(name_for_type("java.util.List<java.lang.String>"), "list");
        assert_eq!(name_for_type("java.net.URL"), "url");
        assert_eq!(name_for_type("a.b"), "bVar");
        assert_eq!(name_for_type("T"), "t");
        // By call.
        assert_eq!(
            name_for_call("getName", "a.B", "java.lang.String").as_deref(),
            Some("name")
        );
        assert_eq!(
            name_for_call("iterator", "java.util.List", "java.util.Iterator").as_deref(),
            Some("it")
        );
        assert_eq!(
            name_for_call("getInstance", "a.Foo", "a.Foo").as_deref(),
            Some("foo")
        );
        assert_eq!(name_for_call("idx", "a.B", "int").as_deref(), Some("iIdx"));
        assert_eq!(
            name_for_call("size", "java.util.List", "int").as_deref(),
            Some("size")
        );
        assert_eq!(
            name_for_call("toString", "java.lang.StringBuilder", "java.lang.String").as_deref(),
            Some("sb")
        );
        assert_eq!(
            name_for_call("toArray", "java.util.List", "java.lang.Object[]").as_deref(),
            Some("array")
        );
        assert_eq!(name_for_call("get", "a.B", "int"), None);
        // Parameters: placeholders only, valid names only.
        assert_eq!(param_name("v3", "int[]").as_deref(), Some("iArr"));
        assert_eq!(param_name("p0", "java.lang.String").as_deref(), Some("str"));
        assert_eq!(param_name("values", "int[]"), None);
        assert_eq!(param_name("p", "int"), None);
        assert_eq!(param_name("v1", "a.\u{d55c}"), None);
        // New objects: a class without a name by its supertype.
        assert_eq!(
            name_for_new("a.B.AnonymousClass0", Some("java.lang.Runnable")).as_deref(),
            Some("runnable")
        );
        assert_eq!(name_for_new("a.B.AnonymousClass0", None), None);
        assert_eq!(
            name_for_new("java.lang.StringBuilder", None).as_deref(),
            Some("sb")
        );
        // Valid Java names only (mangled names passed over).
        assert!(
            valid_name("iIdx")
                && valid_name("$a")
                && !valid_name("objSend-JP2dKIU")
                && !valid_name("2a")
        );
        // Unique: numbered past a taken name or a keyword.
        let mut taken: HashSet<String> =
            ["i".to_string(), "i2".to_string(), "str5".to_string()].into();
        let mut tried = HashMap::new();
        assert_eq!(unique_name("i", &mut taken, &mut tried), "i3");
        assert_eq!(unique_name("str5", &mut taken, &mut tried), "str6");
        assert_eq!(unique_name("enum", &mut taken, &mut tried), "enum2");
        assert_eq!(unique_name("x", &mut taken, &mut tried), "x");
        assert_eq!(unique_name("x", &mut taken, &mut tried), "x2");
        // Identifiers past literals and comments, members marked.
        let ids: Vec<(&str, bool)> = identifiers(
            "a.b(\"c d\", 'e') // f
/* g */ h",
        )
        .into_iter()
        .map(|(_, w, m)| (w, m))
        .collect();
        assert_eq!(ids, [("a", false), ("b", true), ("h", false)]);
        // A name with a mark Java allows past ASCII is one name.
        let ids: Vec<&str> = identifiers("a\u{a3}r0 r0")
            .into_iter()
            .map(|(_, w, _)| w)
            .collect();
        assert_eq!(ids, ["a\u{a3}r0", "r0"]);
        // Marks Java does not take end a name.
        let ids: Vec<&str> = identifiers("r0\u{ab}r1")
            .into_iter()
            .map(|(_, w, _)| w)
            .collect();
        assert_eq!(ids, ["r0", "r1"]);
        let ids: Vec<&str> = identifiers("r0\u{b2} r1\u{661} \u{a838}r2")
            .into_iter()
            .map(|(_, w, _)| w)
            .collect();
        assert_eq!(ids, ["r0", "r1\u{661}", "\u{a838}r2"]);
        // Order by the first use as a name (a member of the same spelling does not count).
        let renames = [
            ("r0".to_string(), "i".to_string()),
            ("r1".to_string(), "i".to_string()),
        ];
        assert_eq!(
            rename_vars("f(this.r1, r0, r1);", &renames),
            "f(this.r1, i, i2);"
        );
        // The names those chosen end up with, made unique.
        let of = HashSet::from(["r1".to_string()]);
        assert_eq!(
            renamed_keeping("f(i, r0, r1);", &renames, &of),
            (
                "f(i, i2, i3);".to_string(),
                HashSet::from(["i3".to_string()])
            )
        );
        // One not renamed keeps its name; nothing renamed, the same.
        let of = HashSet::from(["r1".to_string(), "r2".to_string()]);
        assert_eq!(
            renamed_keeping("f(r0, r1, r2);", &renames, &of).1,
            HashSet::from(["i2".to_string(), "r2".to_string()])
        );
        assert_eq!(renamed_keeping("f(r2);", &[], &of).1, of);
        // Renamed in the order first seen, header too; members, calls and literals kept.
        let text = "void m(int p0) {
    r0 = p0 + this.r0;
    r1 = \"r0\";
    i(r1);
}
";
        let renames = [
            ("r1".to_string(), "i".to_string()),
            ("r0".to_string(), "i".to_string()),
            ("p0".to_string(), "i".to_string()),
        ];
        assert_eq!(
            rename_vars(text, &renames),
            "void m(int i) {
    i2 = i + this.r0;
    i3 = \"r0\";
    i(i3);
}
"
        );
    }

    #[test]
    fn inlined_values() {
        // Operands as written: no operator, cast or array made outside brackets.
        assert!(primary("a.b(c, d)"));
        assert!(primary("\"x + y\""));
        assert!(primary("new t.Foo(a, b)"));
        assert!(!primary("a + b"));
        assert!(!primary("-1"));
        assert!(!primary("(int) x"));
        assert!(!primary("new int[3]"));
        assert!(!primary("a ? b : c"));
        // Grouped unless alone where it goes.
        assert_eq!(
            place("return r0 * 2;", 7, 2, "a + b").as_deref(),
            Some("return (a + b) * 2;")
        );
        assert_eq!(
            place("f(r0, x);", 2, 2, "a + b").as_deref(),
            Some("f(a + b, x);")
        );
        assert_eq!(
            place("r1 = r0;", 5, 2, "a - b").as_deref(),
            Some("r1 = a - b;")
        );
        assert_eq!(
            place("x = r0 == y;", 4, 2, "a - b").as_deref(),
            Some("x = a - b == y;")
        );
        assert_eq!(
            place("x = y == r0;", 9, 2, "a - b").as_deref(),
            Some("x = y == a - b;")
        );
        let line = |offset: u32, text: &str| Line {
            offset,
            text: format!("    {text}\n"),
            drop: Vec::new(),
            stmt: (4, 4 + text.len()),
        };
        let one = |value: u32, name: &str, def_at: u32, use_at: u32| super::super::typed::Inline {
            value,
            name: name.to_string(),
            def_at,
            use_at,
        };
        // Into a statement, then into a branch test (both its forms).
        let mut lines = vec![
            line(0, "r0 = a.b();"),
            line(2, "r1 = r0.c(r0x);"),
            line(4, "r2 = r1 + 1;"),
            line(6, "if (r2 > 0) goto L0;"),
        ];
        let mut jumps = HashMap::from([(
            6,
            Jump {
                kind: JumpKind::If("if (r2 > 0)".into(), "if (r2 <= 0)".into(), 9),
            },
        )]);
        let plan = [one(1, "r0", 0, 2), one(2, "r1", 2, 4), one(3, "r2", 4, 6)];
        let gone = inline_lines(&mut lines, &mut jumps, &mut Vec::new(), &plan);
        assert_eq!(gone, Ok(vec!["r0".into(), "r1".into(), "r2".into()]));
        let text: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(
            text,
            [
                "    \n",
                "    \n",
                "    \n",
                "    if (a.b().c(r0x) + 1 > 0) goto L0;\n"
            ]
        );
        assert!(matches!(
            &jumps.get(&6).map(|j| &j.kind),
            Some(JumpKind::If(a, b, 9)) if a == "if (a.b().c(r0x) + 1 > 0)" && b == "if (a.b().c(r0x) + 1 <= 0)"
        ));
        // What a statement throws, the one it goes into throws; so not into a test after.
        let mut lines = vec![line(0, "r0 = a.b();"), line(2, "r1 = r0.c();")];
        let mut thrown = vec![("r0 = a.b();".to_string(), vec![Box::from("E")])];
        let plan2 = [one(1, "r0", 0, 2)];
        assert!(inline_lines(&mut lines, &mut HashMap::new(), &mut thrown, &plan2).is_ok());
        assert_eq!(
            thrown.first().map(|t| t.0.as_str()),
            Some("r1 = a.b().c();")
        );
        // Read twice, or not written as `name = expr;`: refused, by value.
        let mut lines = vec![line(0, "r0 = a.b();"), line(2, "f(r0, r0);")];
        let plan = [one(7, "r0", 0, 2)];
        assert_eq!(
            inline_lines(&mut lines, &mut HashMap::new(), &mut Vec::new(), &plan),
            Err(7)
        );
        let mut lines = vec![line(0, "r0 += 1;"), line(2, "f(r0);")];
        assert_eq!(
            inline_lines(&mut lines, &mut HashMap::new(), &mut Vec::new(), &plan),
            Err(7)
        );
        // A value of a statement that throws checked exceptions: not into a test.
        let mut lines = vec![line(0, "r0 = a.b();"), line(2, "if (r0 > 0) goto L0;")];
        let mut jumps = HashMap::from([(
            2,
            Jump {
                kind: JumpKind::If("if (r0 > 0)".into(), "if (r0 <= 0)".into(), 9),
            },
        )]);
        let mut thrown = vec![("r0 = a.b();".to_string(), vec![Box::from("E")])];
        assert_eq!(
            inline_lines(&mut lines, &mut jumps, &mut thrown, &plan),
            Err(7)
        );
        // Nothing before a constructor's call of another, nor into it.
        let mut lines = vec![line(0, "r0 = a.b();"), line(2, "super(r0);")];
        assert_eq!(
            inline_lines(&mut lines, &mut HashMap::new(), &mut Vec::new(), &plan),
            Err(7)
        );
    }

    /// The passes' work bounded: steps past it are refused (and so are all after), as
    /// `tidy_end` says; within it, none is; and outside a bound, none ever is.
    #[test]
    fn tidy_work_bounded() {
        use super::Steps;
        let before = super::tidy_begin(1000);
        assert_eq!((0..usize::MAX).steps().count(), 1000);
        assert!(!super::spend(0));
        assert!(super::tidy_end(before));
        let before = super::tidy_begin(1000);
        assert_eq!((0..10).steps().count(), 10);
        assert!(super::spend(990 - 1));
        assert!(!super::tidy_end(before));
        assert!(super::spend(1 << 40) && !super::spent());
    }

    /// Passes over many statements, each within the work: a declaration found its
    /// assignment, a value its one reader and a name its number by what is kept of
    /// those before, not by going over them again.
    #[test]
    fn tidy_passes_scale() {
        let n = 200_000;
        let body = |parts: &[&dyn Fn(usize) -> String]| {
            let mut t = String::from("    void m() {\n");
            for p in parts {
                for k in 0..n {
                    t.push_str(&p(k));
                }
            }
            t.push_str("    }\n");
            t
        };
        let t = std::time::Instant::now();
        let text = body(&[
            &|k| format!("        int r{k};\n"),
            &|k| format!("        r{k} = f();\n"),
            &|k| format!("        h(r{k});\n"),
        ]);
        let before = super::tidy_begin(super::TIDY_WORK);
        let got = declare_at_assign(&text);
        assert!(!super::tidy_end(before));
        assert!(got.contains("\n        int r0 = f();\n") && !got.contains("int r0;"));
        let text = body(&[&|k| format!("        int r{k} = f();\n        h(r{k}, r{k});\n")]);
        let before = super::tidy_begin(super::TIDY_WORK);
        let got = inline_single_use(&text, &HashSet::new());
        assert!(!super::tidy_end(before));
        assert_eq!(got, text);
        let text = body(&[&|k| format!("        int r{k} = f();\n"), &|k| {
            format!("        h(r{k});\n")
        }]);
        let before = super::tidy_begin(super::TIDY_WORK);
        let got = inline_single_use(&text, &HashSet::new());
        assert!(!super::tidy_end(before));
        // (Each read not the next statement: none written there.)
        assert_eq!(got, text);
        let renames: Vec<(String, String)> =
            (0..n).map(|k| (format!("r{k}"), "x".to_string())).collect();
        let text = body(&[&|k| format!("        h(r{k});\n")]);
        let before = super::tidy_begin(super::TIDY_WORK);
        let (got, _) = renamed_keeping(&text, &renames, &HashSet::new());
        assert!(!super::tidy_end(before));
        assert!(got.contains("h(x);\n        h(x2);\n") && got.contains(&format!("h(x{n});")));
        assert!(t.elapsed().as_secs() < 60, "{:?}", t.elapsed());
    }
}
