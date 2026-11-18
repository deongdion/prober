# jadx #1234: an interface method with no super-interface declaring it gets no @Override.
# jadx #1371: a non-abstract instance interface method is a default method.
.class public interface abstract Lt/d/Ghost;
.super Ljava/lang/Object;

.method public abstract setVisibility(I)V
.end method

.method public hello()I
    .registers 2
    const/4 v0, 0x1
    return v0
.end method

.method public static make()I
    .registers 1
    const/4 v0, 0x2
    return v0
.end method
