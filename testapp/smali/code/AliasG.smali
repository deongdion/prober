# A local of the class's type set to `this` once: `this` (Alias); set twice: left; a
# generic class (`this` of another type than the local): left (AliasG).
.class public Lt/smali/AliasG;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/Signature;
    value = {
        "<T:",
        "Ljava/lang/Object;",
        ">",
        "Ljava/lang/Object;"
    }
.end annotation
.field public n:I
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public g()V
    .registers 1
    return-void
.end method
.method public f()V
    .registers 3
    move-object v0, p0
    invoke-virtual {v0}, Lt/smali/AliasG;->g()V
    const/4 v1, 0x1
    iput v1, v0, Lt/smali/AliasG;->n:I
    return-void
.end method
.method public h(Z)V
    .registers 3
    if-eqz p1, :a
    move-object v0, p0
    goto :b
    :a
    move-object v0, p0
    :b
    invoke-virtual {v0}, Lt/smali/AliasG;->g()V
    return-void
.end method
