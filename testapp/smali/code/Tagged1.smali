# The body of Tagged.ONE.
.class final enum Lt/smali/Tagged$1;
.super Lt/smali/Tagged;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Tagged;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x4010
    name = null
.end annotation


.method constructor <init>(Ljava/lang/String;I)V
    .registers 4
    const/4 v0, 0
    invoke-direct {p0, p1, p2, v0}, Lt/smali/Tagged;-><init>(Ljava/lang/String;ILt/smali/Tagged$1;)V
    return-void
.end method

.method public describe()Ljava/lang/String;
    .registers 3
    instance-of v0, p0, Lt/smali/Tagged$1;
    const-string v1, "t"
    return-object v1
.end method
