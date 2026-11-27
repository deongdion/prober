//! The wording of every comment the output carries, in one place. Callers lay comments
//! out (indentation, spaces, line ends) and pass text already safe in a comment
//! (`fallback::comment_text`, `fallback::comment_escaped`).

use std::fmt::{self, Debug, Display};

/// One comment of the output, or the start or end of one written around other text.
pub(crate) enum Note<'a> {
    // Block comments.
    /// Text left out at the class limit.
    Elided,
    BodyBeyondLimit,
    /// Bytecode text left out at its limit.
    CodeBeyondLimit,
    SwitchTargetsTooMany,
    DecodeFailedAt(&'a dyn Debug, &'a dyn fmt::LowerHex),
    DecodeFailed(&'a dyn Debug),
    RenamedFrom(&'a str),
    LoadedFrom(&'a str),
    SourceFile(&'a str),
    ClassFileVersion(&'a dyn Display),
    /// Class flags Java has no modifier for.
    ClassFlags(&'a str),
    /// Member flags Java has no modifier for.
    Flags(&'a str),
    Signature(&'a str),
    AccessModifiedFrom(&'a str),
    Register(&'a dyn Display),
    ThrowsNotThrowable(&'a str),
    Registers {
        registers: &'a dyn Display,
        ins: &'a dyn Display,
        outs: &'a dyn Display,
        this: Option<&'a dyn Display>,
    },
    Payload(&'a dyn Display),
    ArrayData(&'a dyn Display, &'a dyn Display),
    BadPayload(Option<&'a dyn Debug>),
    /// Any text: a name, a value, an instruction.
    Text(&'a str),
    MoveResult,
    CaughtException,
    NotInitialized,
    MaxStack(&'a dyn Display, &'a dyn Display),
    ConstantValue(&'a str),
    ResourceType(&'a dyn fmt::LowerHex),
    /// A member's name written as the dex has it, the work looking up what it is renamed
    /// to being out.
    NotLookedUp,
    /// Start of a comment around text written in place, closed by [`Note::End`].
    Start,
    /// Start of an element default shown, not declared; closed by [`Note::End`].
    DefaultStart,
    End,
    // Line comments.
    LineText(&'a str),
    Line(&'a dyn Display),
    Local(&'a dyn Display, &'a str),
    EndLocal(&'a dyn Display),
    RestartLocal(&'a dyn Display),
    Catch(&'a str),
    /// A throw to the handler at a code offset that no `catch` is written for.
    Uncaught(&'a dyn fmt::LowerHex),
    /// The bits of a NaN that a constant can only write as Java's own NaN.
    NanBits(&'a dyn fmt::LowerHex),
    CatchRange {
        ty: &'a str,
        start: &'a dyn fmt::LowerHex,
        end: &'a dyn fmt::LowerHex,
        handler: &'a dyn Display,
    },
    /// Start of a try range; its handlers follow, then `)`.
    TryStart,
    TryEnd,
}

impl Display for Note<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Note::Elided => f.write_str("/* ... */"),
            Note::BodyBeyondLimit => f.write_str(
                "/* rest of the body left out: its text goes beyond --max-method-text */",
            ),
            Note::CodeBeyondLimit => f.write_str("/* code text beyond its limit */"),
            Note::SwitchTargetsTooMany => f.write_str(
                "/* body left out: its switches name far more targets than it has code */",
            ),
            Note::DecodeFailedAt(kind, at) => {
                write!(
                    f,
                    "/* decode failed: {kind:?} at file offset {:#x} */",
                    Hex(*at)
                )
            }
            Note::DecodeFailed(e) => write!(f, "/* decode failed: {e:?} */"),
            Note::RenamedFrom(s) => write!(f, "/* renamed from: {s} */"),
            Note::LoadedFrom(s) => write!(f, "/* loaded from: {s} */"),
            Note::SourceFile(s) => write!(f, "/* source file: {s} */"),
            Note::ClassFileVersion(v) => write!(f, "/* class file version {v} */"),
            Note::ClassFlags(s) => write!(f, "/* flags: {s} */"),
            Note::Flags(s) => write!(f, "/* {s} */"),
            Note::Signature(s) => write!(f, "/* signature: {s} */"),
            Note::AccessModifiedFrom(s) => write!(f, "/* access modified from: {s} */"),
            Note::Register(r) => write!(f, "/* v{r} */"),
            Note::ThrowsNotThrowable(s) => write!(f, "/* throws (not throwable): {s} */"),
            Note::Registers {
                registers,
                ins,
                outs,
                this,
            } => {
                write!(f, "/* registers: {registers}, ins: {ins}, outs: {outs}")?;
                if let Some(t) = this {
                    write!(f, ", this: v{t}")?;
                }
                f.write_str(" */")
            }
            Note::Payload(units) => write!(f, "/* payload, {units} code units */"),
            Note::ArrayData(width, count) => write!(f, "/* width {width}, count {count} */"),
            Note::BadPayload(Some(kind)) => write!(f, "/* bad payload: {kind:?} */"),
            Note::BadPayload(None) => f.write_str("/* bad payload */"),
            Note::Text(s) => write!(f, "/* {s} */"),
            Note::MoveResult => f.write_str("/* result */"),
            Note::CaughtException => f.write_str("/* caught exception */"),
            Note::NotInitialized => f.write_str("/* not initialized */"),
            Note::MaxStack(stack, locals) => {
                write!(f, "/* max stack: {stack}, max locals: {locals} */")
            }
            Note::ConstantValue(s) => write!(f, "/* ConstantValue: {s} */"),
            Note::ResourceType(t) => write!(f, "/* type 0x{:02x} */", Hex(*t)),
            Note::NotLookedUp => f.write_str("/* name as in the dex: out of lookup work */"),
            Note::Start => f.write_str("/* "),
            Note::DefaultStart => f.write_str("/* default "),
            Note::End => f.write_str(" */"),
            Note::LineText(s) => write!(f, "// {s}"),
            Note::Line(n) => write!(f, "// line {n}"),
            Note::Local(reg, s) => write!(f, "// local v{reg}: {s}"),
            Note::EndLocal(reg) => write!(f, "// end local v{reg}"),
            Note::RestartLocal(reg) => write!(f, "// restart local v{reg}"),
            Note::Catch(s) => write!(f, "// catch {s}"),
            Note::CatchRange {
                ty,
                start,
                end,
                handler,
            } => write!(
                f,
                "// catch {ty} {{{:04x}..{:04x}}} -> {handler}",
                Hex(*start),
                Hex(*end)
            ),
            Note::NanBits(bits) => write!(f, "/* NaN bits {bits:#x} */"),
            Note::Uncaught(at) => write!(
                f,
                "// a throw here goes to the handler at {:#x} (no catch written)",
                at
            ),
            Note::TryStart => f.write_str("// try { ("),
            Note::TryEnd => f.write_str("// } end try"),
        }
    }
}

/// Lower-case hex of a borrowed number, honouring width and flags.
struct Hex<'a>(&'a dyn fmt::LowerHex);

impl fmt::LowerHex for Hex<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::LowerHex::fmt(self.0, f)
    }
}
