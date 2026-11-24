# Constructors that never let `this` be seen but do more: one counts in a static field,
# one reads the list it is given.
.class public Lt/smali/QBase3;
.super Ljava/lang/Object;
.field static n:I
.field size:I
.method public constructor <init>()V
    .registers 2
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    sget v0, Lt/smali/QBase3;->n:I
    add-int/lit8 v0, v0, 0x1
    sput v0, Lt/smali/QBase3;->n:I
    return-void
.end method
.method public constructor <init>(Ljava/util/List;)V
    .registers 3
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    invoke-interface {p1}, Ljava/util/List;->size()I
    move-result v0
    iput v0, p0, Lt/smali/QBase3;->size:I
    return-void
.end method
