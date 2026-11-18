# jadx #976: a private super method is not overridden.
.class public Lt/d/B;
.super Ljava/lang/Object;

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method private a()V
    .registers 1
    return-void
.end method

.method public static s()V
    .registers 0
    return-void
.end method

.method public v()V
    .registers 1
    return-void
.end method
