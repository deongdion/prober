.class public Lt/names/SubMembers;
.super Lt/names/Members;

# Overrides of renamed methods must take the same names; references through the
# subclass must resolve to the declaring class.

.method public a()J
    .registers 3
    const-wide/16 v0, 0x3
    return-wide v0
.end method

.method public if()V
    .registers 1
    return-void
.end method

.method public calls()V
    .registers 3
    invoke-virtual {p0}, Lt/names/SubMembers;->a()J
    invoke-virtual {p0}, Lt/names/SubMembers;->a()I
    iget-object v0, p0, Lt/names/SubMembers;->a:Ljava/lang/String;
    sget v0, Lt/names/SubMembers;->do:I
    return-void
.end method
