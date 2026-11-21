.class public Lt/smali/Narrow;
.super Ljava/lang/Object;

# Int values going where a byte, short or char goes: cast (stores truncate as casts do).
.field sh:S
.field static ch:C

.method public static take(B)V
    .registers 1
    return-void
.end method

.method public static wide(S)V
    .registers 1
    return-void
.end method

.method public store(I[B)V
    .registers 5
    const/4 v0, 0x0
    aput-byte p1, p2, v0
    const/4 v1, 0x5
    aput-byte v1, p2, v0
    const/16 v1, 0xc8
    aput-byte v1, p2, v0
    iput-short p1, p0, Lt/smali/Narrow;->sh:S
    sput-char p1, Lt/smali/Narrow;->ch:C
    const/16 v1, 0x7f
    invoke-static {v1}, Lt/smali/Narrow;->take(B)V
    return-void
.end method

.method public static low(I)C
    .registers 1
    return p0
.end method

.method public static widen([BI)V
    .registers 3
    aget-byte v0, p0, p1
    invoke-static {v0}, Lt/smali/Narrow;->wide(S)V
    return-void
.end method

# A byte goes where a short goes without a cast.
.method public static fromByte(B)V
    .registers 1
    invoke-static {p0}, Lt/smali/Narrow;->wide(S)V
    return-void
.end method
