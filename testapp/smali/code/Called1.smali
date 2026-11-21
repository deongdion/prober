# The body of Called.ONE.
.class final enum Lt/smali/Called$1;
.super Lt/smali/Called;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Called;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x4010
    name = null
.end annotation


.method constructor <init>(Ljava/lang/String;I)V
    .registers 4
    const/4 v0, 0
    invoke-direct {p0, p1, p2, v0}, Lt/smali/Called;-><init>(Ljava/lang/String;ILt/smali/CalledMark;)V
    return-void
.end method
