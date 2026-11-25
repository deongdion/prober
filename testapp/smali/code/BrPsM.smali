# (review 188) The walk skips BrPsM's static f(Object): BrRtB declares f(T) with a
# signature, so BrPsP's bridge counts (raw).
.class public Lt/smali/BrPsM;
.super Lt/smali/BrRtB;
.annotation system Ldalvik/annotation/Signature;
    value = { "<T:", "Ljava/lang/Object;", ">", "Lt/smali/BrRtB<", "TT;", ">;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/BrRtB;-><init>()V
    return-void
.end method
.method public static f(Ljava/lang/Object;)V
    .registers 1
    return-void
.end method
