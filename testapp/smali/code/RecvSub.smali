# A class whose superclass may add instance methods: its static methods stay qualified
# in its instance methods (restructure mode).
.class public Lt/smali/RecvSub;
.super Lt/smali/Recv;

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/Recv;-><init>()V
    return-void
.end method

.method public static two()I
    .registers 1
    const/4 v0, 0x2
    return v0
.end method

.method public twice()I
    .registers 2
    invoke-static {}, Lt/smali/RecvSub;->two()I
    move-result v0
    return v0
.end method
