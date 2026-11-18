//! Dalvik opcode table.

/// Instruction encoding format (Dalvik "format ids").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    F10x,
    F12x,
    F11n,
    F11x,
    F10t,
    F20t,
    F22x,
    F21t,
    F21s,
    F21h,
    F21c,
    F23x,
    F22b,
    F22t,
    F22s,
    F22c,
    F30t,
    F32x,
    F31i,
    F31t,
    F31c,
    F35c,
    F3rc,
    F45cc,
    F4rcc,
    F51l,
}

impl Format {
    /// Size in 16-bit code units.
    pub const fn units(self) -> u32 {
        use Format::*;
        match self {
            F10x | F12x | F11n | F11x | F10t => 1,
            F20t | F22x | F21t | F21s | F21h | F21c | F23x | F22b | F22t | F22s | F22c => 2,
            F30t | F32x | F31i | F31t | F31c | F35c | F3rc => 3,
            F45cc | F4rcc => 4,
            F51l => 5,
        }
    }
}

/// What the instruction's index operand refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexKind {
    None,
    String,
    Type,
    Field,
    Method,
    /// Method plus proto (invoke-polymorphic).
    MethodProto,
    CallSite,
    MethodHandle,
    Proto,
}

#[derive(Debug, Clone, Copy)]
pub struct OpInfo {
    pub name: &'static str,
    pub format: Format,
    pub index: IndexKind,
}

const fn op(name: &'static str, format: Format, index: IndexKind) -> OpInfo {
    OpInfo {
        name,
        format,
        index,
    }
}

use Format::*;
use IndexKind as I;

const UNUSED: OpInfo = op("unused", F10x, I::None);

/// Opcode table indexed by the low byte of the first code unit.
pub static OPCODES: [OpInfo; 256] = build();

const fn build() -> [OpInfo; 256] {
    let mut t = [UNUSED; 256];
    t[0x00] = op("nop", F10x, I::None);
    t[0x01] = op("move", F12x, I::None);
    t[0x02] = op("move/from16", F22x, I::None);
    t[0x03] = op("move/16", F32x, I::None);
    t[0x04] = op("move-wide", F12x, I::None);
    t[0x05] = op("move-wide/from16", F22x, I::None);
    t[0x06] = op("move-wide/16", F32x, I::None);
    t[0x07] = op("move-object", F12x, I::None);
    t[0x08] = op("move-object/from16", F22x, I::None);
    t[0x09] = op("move-object/16", F32x, I::None);
    t[0x0a] = op("move-result", F11x, I::None);
    t[0x0b] = op("move-result-wide", F11x, I::None);
    t[0x0c] = op("move-result-object", F11x, I::None);
    t[0x0d] = op("move-exception", F11x, I::None);
    t[0x0e] = op("return-void", F10x, I::None);
    t[0x0f] = op("return", F11x, I::None);
    t[0x10] = op("return-wide", F11x, I::None);
    t[0x11] = op("return-object", F11x, I::None);
    t[0x12] = op("const/4", F11n, I::None);
    t[0x13] = op("const/16", F21s, I::None);
    t[0x14] = op("const", F31i, I::None);
    t[0x15] = op("const/high16", F21h, I::None);
    t[0x16] = op("const-wide/16", F21s, I::None);
    t[0x17] = op("const-wide/32", F31i, I::None);
    t[0x18] = op("const-wide", F51l, I::None);
    t[0x19] = op("const-wide/high16", F21h, I::None);
    t[0x1a] = op("const-string", F21c, I::String);
    t[0x1b] = op("const-string/jumbo", F31c, I::String);
    t[0x1c] = op("const-class", F21c, I::Type);
    t[0x1d] = op("monitor-enter", F11x, I::None);
    t[0x1e] = op("monitor-exit", F11x, I::None);
    t[0x1f] = op("check-cast", F21c, I::Type);
    t[0x20] = op("instance-of", F22c, I::Type);
    t[0x21] = op("array-length", F12x, I::None);
    t[0x22] = op("new-instance", F21c, I::Type);
    t[0x23] = op("new-array", F22c, I::Type);
    t[0x24] = op("filled-new-array", F35c, I::Type);
    t[0x25] = op("filled-new-array/range", F3rc, I::Type);
    t[0x26] = op("fill-array-data", F31t, I::None);
    t[0x27] = op("throw", F11x, I::None);
    t[0x28] = op("goto", F10t, I::None);
    t[0x29] = op("goto/16", F20t, I::None);
    t[0x2a] = op("goto/32", F30t, I::None);
    t[0x2b] = op("packed-switch", F31t, I::None);
    t[0x2c] = op("sparse-switch", F31t, I::None);
    let cmp = [
        "cmpl-float",
        "cmpg-float",
        "cmpl-double",
        "cmpg-double",
        "cmp-long",
    ];
    let mut i = 0;
    while i < cmp.len() {
        t[0x2d + i] = op(cmp[i], F23x, I::None);
        i += 1;
    }
    let ifs = ["if-eq", "if-ne", "if-lt", "if-ge", "if-gt", "if-le"];
    let ifz = ["if-eqz", "if-nez", "if-ltz", "if-gez", "if-gtz", "if-lez"];
    i = 0;
    while i < 6 {
        t[0x32 + i] = op(ifs[i], F22t, I::None);
        t[0x38 + i] = op(ifz[i], F21t, I::None);
        i += 1;
    }
    let arr = [
        "aget",
        "aget-wide",
        "aget-object",
        "aget-boolean",
        "aget-byte",
        "aget-char",
        "aget-short",
        "aput",
        "aput-wide",
        "aput-object",
        "aput-boolean",
        "aput-byte",
        "aput-char",
        "aput-short",
    ];
    let inst = [
        "iget",
        "iget-wide",
        "iget-object",
        "iget-boolean",
        "iget-byte",
        "iget-char",
        "iget-short",
        "iput",
        "iput-wide",
        "iput-object",
        "iput-boolean",
        "iput-byte",
        "iput-char",
        "iput-short",
    ];
    let stat = [
        "sget",
        "sget-wide",
        "sget-object",
        "sget-boolean",
        "sget-byte",
        "sget-char",
        "sget-short",
        "sput",
        "sput-wide",
        "sput-object",
        "sput-boolean",
        "sput-byte",
        "sput-char",
        "sput-short",
    ];
    i = 0;
    while i < 14 {
        t[0x44 + i] = op(arr[i], F23x, I::None);
        t[0x52 + i] = op(inst[i], F22c, I::Field);
        t[0x60 + i] = op(stat[i], F21c, I::Field);
        i += 1;
    }
    let inv = [
        "invoke-virtual",
        "invoke-super",
        "invoke-direct",
        "invoke-static",
        "invoke-interface",
    ];
    let invr = [
        "invoke-virtual/range",
        "invoke-super/range",
        "invoke-direct/range",
        "invoke-static/range",
        "invoke-interface/range",
    ];
    i = 0;
    while i < 5 {
        t[0x6e + i] = op(inv[i], F35c, I::Method);
        t[0x74 + i] = op(invr[i], F3rc, I::Method);
        i += 1;
    }
    let un = [
        "neg-int",
        "not-int",
        "neg-long",
        "not-long",
        "neg-float",
        "neg-double",
        "int-to-long",
        "int-to-float",
        "int-to-double",
        "long-to-int",
        "long-to-float",
        "long-to-double",
        "float-to-int",
        "float-to-long",
        "float-to-double",
        "double-to-int",
        "double-to-long",
        "double-to-float",
        "int-to-byte",
        "int-to-char",
        "int-to-short",
    ];
    i = 0;
    while i < un.len() {
        t[0x7b + i] = op(un[i], F12x, I::None);
        i += 1;
    }
    let bin = [
        "add-int",
        "sub-int",
        "mul-int",
        "div-int",
        "rem-int",
        "and-int",
        "or-int",
        "xor-int",
        "shl-int",
        "shr-int",
        "ushr-int",
        "add-long",
        "sub-long",
        "mul-long",
        "div-long",
        "rem-long",
        "and-long",
        "or-long",
        "xor-long",
        "shl-long",
        "shr-long",
        "ushr-long",
        "add-float",
        "sub-float",
        "mul-float",
        "div-float",
        "rem-float",
        "add-double",
        "sub-double",
        "mul-double",
        "div-double",
        "rem-double",
    ];
    let bin2 = [
        "add-int/2addr",
        "sub-int/2addr",
        "mul-int/2addr",
        "div-int/2addr",
        "rem-int/2addr",
        "and-int/2addr",
        "or-int/2addr",
        "xor-int/2addr",
        "shl-int/2addr",
        "shr-int/2addr",
        "ushr-int/2addr",
        "add-long/2addr",
        "sub-long/2addr",
        "mul-long/2addr",
        "div-long/2addr",
        "rem-long/2addr",
        "and-long/2addr",
        "or-long/2addr",
        "xor-long/2addr",
        "shl-long/2addr",
        "shr-long/2addr",
        "ushr-long/2addr",
        "add-float/2addr",
        "sub-float/2addr",
        "mul-float/2addr",
        "div-float/2addr",
        "rem-float/2addr",
        "add-double/2addr",
        "sub-double/2addr",
        "mul-double/2addr",
        "div-double/2addr",
        "rem-double/2addr",
    ];
    i = 0;
    while i < 32 {
        t[0x90 + i] = op(bin[i], F23x, I::None);
        t[0xb0 + i] = op(bin2[i], F12x, I::None);
        i += 1;
    }
    let lit16 = [
        "add-int/lit16",
        "rsub-int",
        "mul-int/lit16",
        "div-int/lit16",
        "rem-int/lit16",
        "and-int/lit16",
        "or-int/lit16",
        "xor-int/lit16",
    ];
    i = 0;
    while i < 8 {
        t[0xd0 + i] = op(lit16[i], F22s, I::None);
        i += 1;
    }
    let lit8 = [
        "add-int/lit8",
        "rsub-int/lit8",
        "mul-int/lit8",
        "div-int/lit8",
        "rem-int/lit8",
        "and-int/lit8",
        "or-int/lit8",
        "xor-int/lit8",
        "shl-int/lit8",
        "shr-int/lit8",
        "ushr-int/lit8",
    ];
    i = 0;
    while i < 11 {
        t[0xd8 + i] = op(lit8[i], F22b, I::None);
        i += 1;
    }
    t[0xfa] = op("invoke-polymorphic", F45cc, I::MethodProto);
    t[0xfb] = op("invoke-polymorphic/range", F4rcc, I::MethodProto);
    t[0xfc] = op("invoke-custom", F35c, I::CallSite);
    t[0xfd] = op("invoke-custom/range", F3rc, I::CallSite);
    t[0xfe] = op("const-method-handle", F21c, I::MethodHandle);
    t[0xff] = op("const-method-type", F21c, I::Proto);
    t
}
