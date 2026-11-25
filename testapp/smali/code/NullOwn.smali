# `null` to overloads of an app class whose superclass is a platform one (restructure
# mode): its own methods cast to whatever the platform has of their name; one
# overriding a platform method (signature unknown) left bare.
.class public Lt/smali/NullOwn;
.super Ljava/lang/Thread;

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Thread;-><init>()V
    return-void
.end method

.method public static start(Ljava/lang/CharSequence;)I
    .registers 2
    const/4 v0, 0x1
    return v0
.end method

.method public static start(Ljava/lang/Thread;)I
    .registers 2
    const/4 v0, 0x2
    return v0
.end method

.method public equals(Ljava/lang/Object;)Z
    .registers 3
    const/4 v0, 0x0
    return v0
.end method

.method public equals(Ljava/lang/Thread;)Z
    .registers 3
    const/4 v0, 0x1
    return v0
.end method

.method public calls()Z
    .registers 3
    const/4 v0, 0x0
    invoke-static {v0}, Lt/smali/NullOwn;->start(Ljava/lang/CharSequence;)I
    invoke-virtual {p0, v0}, Lt/smali/NullOwn;->equals(Ljava/lang/Object;)Z
    move-result v1
    return v1
.end method

# A bridge (not the app's own): cast where no platform class on the way has its name.
.method public static bridge synthetic pass(Ljava/lang/CharSequence;)I
    .registers 2
    const/4 v0, 0x3
    return v0
.end method

.method public static pass(Ljava/lang/Number;)I
    .registers 2
    const/4 v0, 0x4
    return v0
.end method

.method public static bridged()I
    .registers 2
    const/4 v0, 0x0
    invoke-static {v0}, Lt/smali/NullOwn;->pass(Ljava/lang/CharSequence;)I
    move-result v1
    return v1
.end method
