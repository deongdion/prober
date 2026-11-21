# A constructor whose super() is the first statement of a labeled block.
.class public Lt/smali/Lab;
.super Ljava/lang/Object;

.field count:I

.method public constructor <init>(II)V
    .registers 4
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    if-eqz p1, :a
    if-eqz p2, :b
    iput p1, p0, Lt/smali/Lab;->count:I
    :a
    iput p2, p0, Lt/smali/Lab;->count:I
    :b
    return-void
.end method
