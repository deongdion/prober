# Another class relying on an enum's constant list.
.class public Lt/smali/ValsUser;
.super Ljava/lang/Object;

.method static all()Ljava/lang/Object;
    .registers 1
    sget-object v0, Lt/smali/Vals;->$VALUES:[Lt/smali/Vals;
    return-object v0
.end method
