# Statements before a constructor that is quiet but not pure: they stay before it (it
# could see what they do).
.class public Lt/smali/Q4;
.super Lt/smali/QBase3;
.field static seen:I
.method public constructor <init>()V
    .registers 2
    sget v0, Lt/smali/QBase3;->n:I
    sput v0, Lt/smali/Q4;->seen:I
    invoke-direct {p0}, Lt/smali/QBase3;-><init>()V
    return-void
.end method
.method public constructor <init>(Ljava/util/List;)V
    .registers 3
    const-string v0, "x"
    invoke-interface {p1, v0}, Ljava/util/List;->add(Ljava/lang/Object;)Z
    invoke-direct {p0, p1}, Lt/smali/QBase3;-><init>(Ljava/util/List;)V
    return-void
.end method
