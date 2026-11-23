.class final enum Lt/smali/SnE$1;
.super Lt/smali/SnE;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/SnE;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x4010
    name = null
.end annotation

.method constructor <init>(Ljava/lang/String;I)V
    .registers 4
    const/4 v0, 0
    invoke-direct {p0, p1, p2, v0}, Lt/smali/SnE;-><init>(Ljava/lang/String;ILt/smali/SnE$1;)V
    return-void
.end method

.method public boom(Ljava/lang/Throwable;)V
    .registers 2
    throw p1
.end method
