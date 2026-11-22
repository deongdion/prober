# Values for super(...) computed in another order than its arguments: left before it.
.class public Lt/smali/Ord;
.super Lt/smali/OrdBase;

.method public constructor <init>()V
    .registers 3
    invoke-static {}, Lt/smali/Ord;->a()I
    move-result v0
    invoke-static {}, Lt/smali/Ord;->b()I
    move-result v1
    invoke-direct {p0, v1, v0}, Lt/smali/OrdBase;-><init>(II)V
    return-void
.end method

.method public constructor <init>(I)V
    .registers 4
    invoke-static {}, Lt/smali/Ord;->a()I
    move-result v0
    div-int v1, p1, p1
    invoke-direct {p0, v1, v0}, Lt/smali/OrdBase;-><init>(II)V
    return-void
.end method

.method static a()I
    .registers 1
    const/4 v0, 1
    return v0
.end method

.method static b()I
    .registers 1
    const/4 v0, 2
    return v0
.end method
