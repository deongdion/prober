# The body of Mood2.ONE.
.class final enum Lt/smali/Mood2$1;
.super Lt/smali/Mood2;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Mood2;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x4010
    name = null
.end annotation


.method constructor <init>(Ljava/lang/String;I)V
    .registers 4
    const/4 v0, 0
    invoke-direct {p0, p1, p2, v0}, Lt/smali/Mood2;-><init>(Ljava/lang/String;ILt/smali/Mood2$1;)V
    return-void
.end method

.method public describe()Ljava/lang/String;
    .registers 2
    invoke-static {}, Lt/smali/Mood2$1;->helper()Ljava/lang/String;
    move-result-object v0
    return-object v0
.end method
