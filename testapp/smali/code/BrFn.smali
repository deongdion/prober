# A generic interface a kept bridge overrides with the erased types (review: raw supertypes).
.class public interface abstract Lt/smali/BrFn;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/Signature;
    value = { "<T:", "Ljava/lang/Object;", "R:", "Ljava/lang/Object;", ">", "Ljava/lang/Object;" }
.end annotation
.method public abstract apply(Ljava/lang/Object;)Ljava/lang/Object;
    .annotation system Ldalvik/annotation/Signature;
        value = { "(TT;)TR;" }
    .end annotation
.end method
.method public abstract take(Ljava/lang/Object;)V
    .annotation system Ldalvik/annotation/Signature;
        value = { "(TT;)V" }
    .end annotation
.end method
