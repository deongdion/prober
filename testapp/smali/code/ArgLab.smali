# (labeled blocks) A constructor computing its this(...) call's arguments, the second
# in a labeled block the first is computed at the start of: each by a static method.
.class public Lt/smali/ArgLab;
.super Ljava/lang/Object;
.method public constructor <init>(ILjava/lang/String;)V
    .registers 3
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public constructor <init>(Ljava/lang/String;)V
    .registers 4
    invoke-virtual {p1}, Ljava/lang/String;->length()I
    move-result v0
    invoke-virtual {p1}, Ljava/lang/String;->hashCode()I
    move-result v1
    if-eqz v1, :zero
    invoke-virtual {p1}, Ljava/lang/String;->trim()Ljava/lang/String;
    move-result-object v1
    goto :call
    :zero
    const/4 v1, 0x0
    :call
    invoke-direct {p0, v0, v1}, Lt/smali/ArgLab;-><init>(ILjava/lang/String;)V
    return-void
.end method
