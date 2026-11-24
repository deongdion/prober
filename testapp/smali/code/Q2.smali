# A check of a parameter (a call not naming `this`) before a quiet superclass
# constructor taking nothing: the call goes first, the check after it.
.class public Lt/smali/Q2;
.super Lt/smali/QBase2;
.method public constructor <init>(Ljava/lang/Object;)V
    .registers 3
    const-string v0, "o"
    invoke-static {p1, v0}, Ljava/util/Objects;->requireNonNull(Ljava/lang/Object;Ljava/lang/String;)Ljava/lang/Object;
    invoke-direct {p0}, Lt/smali/QBase2;-><init>()V
    return-void
.end method
