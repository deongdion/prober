# A constructor that only sets its own field: nothing sees `this`.
.class public Lt/smali/QBase;
.super Ljava/lang/Object;
.field n:I
.method public constructor <init>(I)V
    .registers 2
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    iput p1, p0, Lt/smali/QBase;->n:I
    return-void
.end method
