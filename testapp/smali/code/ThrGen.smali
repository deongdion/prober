# (stub constructors) A constructor throwing a parameter of a type variable's type: a
# static method cannot name it, so the body stays as it is.
.class public Lt/smali/ThrGen;
.super Lt/smali/ThrBase;
.annotation system Ldalvik/annotation/Signature;
    value = {
        "<E:",
        "Ljava/lang/RuntimeException;",
        ">",
        "Lt/smali/ThrBase;"
    }
.end annotation
.method public constructor <init>(Ljava/lang/RuntimeException;)V
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(TE;)V"
        }
    .end annotation
    throw p1
.end method
