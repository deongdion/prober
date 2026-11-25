# (review 197) A nested class without InnerClass (as R8 leaves them): written static,
# its constructors taking all their parameters.
.class public Lt/smali/ThrNs$A;
.super Ljava/lang/Object;
.method public constructor <init>(I)V
    .registers 2
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
