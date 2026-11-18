# jadx #387: an override with weaker access than the overridden method.
.class public abstract Lt/d/AbsBase;
.super Ljava/lang/Object;

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public abstract m()V
.end method

.method protected p()V
    .registers 1
    return-void
.end method
