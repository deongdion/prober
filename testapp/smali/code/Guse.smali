# A local of the erased type passed to a parameter or stored in a field of a class type
# variable: cast to it, unless the method's own type variable of that name hides it.
.class public Lt/smali/Guse;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/Signature;
    value = {
        "<K:",
        "Ljava/lang/Object;",
        "V:",
        "Ljava/lang/Object;",
        "N:",
        "Ljava/lang/Number;",
        "C:",
        "Ljava/lang/Object;",
        ":Ljava/lang/Comparable;",
        ">",
        "Ljava/lang/Object;"
    }
.end annotation
.field public value:Ljava/lang/Object;
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "TK;"
        }
    .end annotation
.end field
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public put(Ljava/lang/Object;Ljava/lang/Object;)V
    .registers 3
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(TK;TV;)V"
        }
    .end annotation
    return-void
.end method
.field public lost:Ljava/lang/Object;
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "TZ;"
        }
    .end annotation
.end field
.method public cmp(Ljava/lang/Object;)V
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(TC;)V"
        }
    .end annotation
    return-void
.end method
.method public num(Ljava/lang/Number;)V
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(TN;)V"
        }
    .end annotation
    return-void
.end method
.method public own(Ljava/lang/Object;)V
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "<K:",
            "Ljava/lang/Object;",
            ">(TK;)V"
        }
    .end annotation
    return-void
.end method
.method public two(Ljava/lang/Integer;)Ljava/lang/String;
    .registers 2
    const/4 v0, 0x0
    return-object v0
.end method
.method public two(Ljava/lang/Object;)V
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(TK;)V"
        }
    .end annotation
    return-void
.end method
.method public copy([Ljava/lang/Object;)V
    .registers 3
    const/4 v0, 0x0
    aget-object v0, p1, v0
    invoke-virtual {p0, v0, v0}, Lt/smali/Guse;->put(Ljava/lang/Object;Ljava/lang/Object;)V
    iput-object v0, p0, Lt/smali/Guse;->value:Ljava/lang/Object;
    iput-object v0, p0, Lt/smali/Guse;->lost:Ljava/lang/Object;
    invoke-virtual {p0, v0}, Lt/smali/Guse;->own(Ljava/lang/Object;)V
    invoke-virtual {p0, v0}, Lt/smali/Guse;->two(Ljava/lang/Object;)V
    invoke-virtual {p0, v0}, Lt/smali/Guse;->cmp(Ljava/lang/Object;)V
    invoke-virtual {p0, v0}, Lt/smali/Guse;->num(Ljava/lang/Number;)V
    return-void
.end method
.method public hidden([Ljava/lang/Object;)V
    .registers 3
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "<K:",
            "Ljava/lang/Object;",
            ">([",
            "Ljava/lang/Object;",
            ")V"
        }
    .end annotation
    const/4 v0, 0x1
    aget-object v0, p1, v0
    invoke-virtual {p0, v0, v0}, Lt/smali/Guse;->put(Ljava/lang/Object;Ljava/lang/Object;)V
    return-void
.end method
