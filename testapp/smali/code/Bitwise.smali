# Tests of booleans joined by `&` or `|` (restructure mode): by `&&` or `||` where what
# would be skipped reads with no effect (a field of `this`), negated by De Morgan's
# laws; as written where it calls a method or reads a volatile field.
.class public Lt/smali/Bitwise;
.super Ljava/lang/Object;

.field public a:Z
.field public b:Z
.field public volatile v:Z

.method public f()Z
    .registers 2
    const/4 v0, 1
    return v0
.end method

.method public g()V
    .registers 1
    return-void
.end method

.method public both()V
    .registers 3
    iget-boolean v0, p0, Lt/smali/Bitwise;->a:Z
    iget-boolean v1, p0, Lt/smali/Bitwise;->b:Z
    and-int/2addr v0, v1
    if-eqz v0, :end
    invoke-virtual {p0}, Lt/smali/Bitwise;->g()V
    :end
    return-void
.end method

.method public neither()V
    .registers 3
    iget-boolean v0, p0, Lt/smali/Bitwise;->a:Z
    iget-boolean v1, p0, Lt/smali/Bitwise;->b:Z
    or-int/2addr v0, v1
    if-nez v0, :end
    invoke-virtual {p0}, Lt/smali/Bitwise;->g()V
    :end
    return-void
.end method

.method public called()V
    .registers 3
    iget-boolean v0, p0, Lt/smali/Bitwise;->a:Z
    invoke-virtual {p0}, Lt/smali/Bitwise;->f()Z
    move-result v1
    and-int/2addr v0, v1
    if-eqz v0, :end
    invoke-virtual {p0}, Lt/smali/Bitwise;->g()V
    :end
    return-void
.end method

.method public fenced()V
    .registers 3
    iget-boolean v0, p0, Lt/smali/Bitwise;->a:Z
    iget-boolean v1, p0, Lt/smali/Bitwise;->v:Z
    and-int/2addr v0, v1
    if-eqz v0, :end
    invoke-virtual {p0}, Lt/smali/Bitwise;->g()V
    :end
    return-void
.end method
