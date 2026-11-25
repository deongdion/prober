# Generic BnY<T>; BnY$X is nested by name alone (no InnerClass), names no type variable,
# made only in an instance method of G. BnYUse names it as BnY<String>.X (outer arguments).
# (review 183); BnY$Z is named so only within a type argument. A static class cannot be selected from a parameterized type, so as declared.
.class public Lt/smali/BnY;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/Signature;
    value = { "<T:", "Ljava/lang/Object;", ">", "Ljava/lang/Object;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public mk()Ljava/lang/Object;
    .registers 2
    new-instance v0, Lt/smali/BnY$X;
    invoke-direct {v0}, Lt/smali/BnY$X;-><init>()V
    return-object v0
.end method

.method public mkZ()Ljava/lang/Object;
    .registers 2
    new-instance v0, Lt/smali/BnY$Z;
    invoke-direct {v0}, Lt/smali/BnY$Z;-><init>()V
    return-object v0
.end method
