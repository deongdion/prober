.class public Lt/names/Members;
.super Ljava/lang/Object;

# Fields sharing one name with different types (legal in dex, not in Java).
.field public a:I
.field public a:J
.field public a:Ljava/lang/String;

# Invalid Java identifiers as field names.
.field public static do:I = 0x1
.field public static 0x:I
.field public static a-b:I
.field public static $:I
.field public static 한글:I

# Methods differing only by return type (legal in dex, not in Java).
.method public a()I
    .registers 2
    const/4 v0, 0x1
    return v0
.end method

.method public a()J
    .registers 3
    const-wide/16 v0, 0x2
    return-wide v0
.end method

.method public a()Ljava/lang/String;
    .registers 2
    const/4 v0, 0x0
    return-object v0
.end method

# Invalid identifiers as method names.
.method public if()V
    .registers 1
    return-void
.end method

.method public static -$$Nest$mrun(Lt/names/Members;)V
    .registers 1
    return-void
.end method

.method public toArgb-8_81llA(J)I
    .registers 4
    const/4 v0, 0x0
    return v0
.end method

# A method named like a field.
.method public do()I
    .registers 2
    sget v0, Lt/names/Members;->do:I
    return v0
.end method

# References to colliding members must name the same members as their declarations.
.method public uses()V
    .registers 4
    iget v0, p0, Lt/names/Members;->a:I
    iget-wide v1, p0, Lt/names/Members;->a:J
    invoke-virtual {p0}, Lt/names/Members;->a()J
    invoke-virtual {p0}, Lt/names/Members;->if()V
    invoke-static {p0}, Lt/names/Members;->-$$Nest$mrun(Lt/names/Members;)V
    return-void
.end method
