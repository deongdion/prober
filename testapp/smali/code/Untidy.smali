# Values each read twice: declared with their values (restructure mode), unless tidying
# the text runs out of work (--max-tidy-work), when the body is written as before it.
.class public Lt/smali/Untidy;
.super Ljava/lang/Object;

.method public static h(I)V
    .registers 1
    return-void
.end method

.method public static f()I
    .registers 1
    const/4 v0, 0
    return v0
.end method

.method public static m()V
    .registers 1
    invoke-static {}, Lt/smali/Untidy;->f()I
    move-result v0
    invoke-static {v0}, Lt/smali/Untidy;->h(I)V
    invoke-static {v0}, Lt/smali/Untidy;->h(I)V
    invoke-static {}, Lt/smali/Untidy;->f()I
    move-result v0
    invoke-static {v0}, Lt/smali/Untidy;->h(I)V
    invoke-static {v0}, Lt/smali/Untidy;->h(I)V
    return-void
.end method
