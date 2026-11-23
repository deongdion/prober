# A call on a parameter with a wildcard type argument, its value in a temporary: made
# on the raw type.
.class public Lt/smali/Rawr;
.super Ljava/lang/Object;
.method public static apply(Ljava/util/function/Function;Ljava/lang/Object;)V
    .registers 3
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "<T:",
            "Ljava/lang/Object;",
            ">(",
            "Ljava/util/function/Function<",
            "-TT;*>;",
            "Ljava/lang/Object;",
            ")V"
        }
    .end annotation
    invoke-interface {p0, p1}, Ljava/util/function/Function;->apply(Ljava/lang/Object;)Ljava/lang/Object;
    move-result-object v0
    invoke-static {v0}, Ljava/util/Objects;->requireNonNull(Ljava/lang/Object;)Ljava/lang/Object;
    return-void
.end method
