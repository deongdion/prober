# (review 188) A visibility bridge of array, nested-class and wide parameters (invoke-super/range): left out, BrKBase<String> stays.
.class public Lt/smali/BrKP;
.super Lt/smali/BrKBase;
.annotation system Ldalvik/annotation/Signature;
    value = { "Lt/smali/BrKBase<", "Ljava/lang/String;", ">;" }
.end annotation
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/BrKBase;-><init>()V
    return-void
.end method
.method public bridge synthetic put([Ljava/lang/String;Lt/smali/BrKBase$In;J)V
    .registers 6
    invoke-super/range {p0 .. p4}, Lt/smali/BrKBase;->put([Ljava/lang/String;Lt/smali/BrKBase$In;J)V
    return-void
.end method
