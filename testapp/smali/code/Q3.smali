# A statement setting the value the call passes (computed by a static method in its
# place: the statements keep their order), or a branch before a call passing nothing (stays).
.class public Lt/smali/Q3;
.super Lt/smali/QBase2;
.method public constructor <init>(Ljava/lang/Object;I)V
    .registers 4
    invoke-static {p2}, Lt/smali/QBase2;->f(I)I
    move-result p2
    const-string v0, "o"
    invoke-static {p1, v0}, Ljava/util/Objects;->requireNonNull(Ljava/lang/Object;Ljava/lang/String;)Ljava/lang/Object;
    invoke-direct {p0, p2}, Lt/smali/QBase2;-><init>(I)V
    return-void
.end method
.method public constructor <init>(Ljava/lang/Object;)V
    .registers 3
    if-nez p1, :ok
    const-string v0, "o"
    invoke-static {v0}, Ljava/util/Objects;->requireNonNull(Ljava/lang/Object;)Ljava/lang/Object;
    :ok
    invoke-direct {p0}, Lt/smali/QBase2;-><init>()V
    return-void
.end method
