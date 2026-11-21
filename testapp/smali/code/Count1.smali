# The body of Count.ONE.
.class final enum Lt/smali/Count$1;
.super Lt/smali/Count;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Count;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x4010
    name = null
.end annotation
.field static n:I

.method constructor <init>(Ljava/lang/String;I)V
    .registers 4
    const/4 v0, 0
    invoke-direct {p0, p1, p2, v0}, Lt/smali/Count;-><init>(Ljava/lang/String;ILt/smali/Count$1;)V
    return-void
.end method
