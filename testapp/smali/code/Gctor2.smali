# A constructor calling another of the class whose parameter is of a class type variable,
# with a local of its erasure: cast to it (Gctor); two constructors of that number of
# parameters: left (Gctor2).
.class public Lt/smali/Gctor2;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/Signature;
    value = {
        "<T:",
        "Ljava/lang/Object;",
        ">",
        "Ljava/lang/Object;"
    }
.end annotation
.method public constructor <init>(Ljava/lang/Object;Ljava/lang/String;)V
    .registers 3
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(TT;Ljava/lang/String;)V"
        }
    .end annotation
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public constructor <init>(Ljava/lang/Object;)V
    .registers 3
    const-string v0, "x"
    invoke-direct {p0, p1, v0}, Lt/smali/Gctor2;-><init>(Ljava/lang/Object;Ljava/lang/String;)V
    return-void
.end method
.method public constructor <init>(Ljava/lang/Object;Ljava/lang/Integer;)V
    .registers 3
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
