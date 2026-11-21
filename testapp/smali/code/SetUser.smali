# Another class relying on an enum's constant list.
.class public Lt/smali/SetUser;
.super Ljava/lang/Object;

.method static reset()V
    .registers 1
    const/4 v0, 0
    sput-object v0, Lt/smali/Set;->TWO:Lt/smali/Set;
    return-void
.end method
