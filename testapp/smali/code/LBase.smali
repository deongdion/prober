# A constructor calling a method on `this`: a subclass may see its fields.
.class public Lt/smali/LBase;
.super Ljava/lang/Object;
.method public constructor <init>(I)V
    .registers 2
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    invoke-virtual {p0}, Lt/smali/LBase;->m()V
    return-void
.end method
.method public m()V
    .registers 1
    return-void
.end method
