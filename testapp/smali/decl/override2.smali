# jadx #976: C.a does not override the private B.a; static s() hides, does not override.
.class public Lt/d/C;
.super Lt/d/B;

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/d/B;-><init>()V
    return-void
.end method

.method public a()V
    .registers 1
    return-void
.end method

.method public static s()V
    .registers 0
    return-void
.end method

.method public v()V
    .registers 1
    return-void
.end method
