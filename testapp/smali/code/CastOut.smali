# A cast and an array store Java takes as they are: with the lookup work out (what Java
# takes not known), each through Object, which Java takes whatever the types.
.class public Lt/smali/CastOut;
.super Ljava/lang/Object;
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public static cast(Ljava/lang/CharSequence;)Ljava/lang/String;
    .registers 1
    check-cast p0, Ljava/lang/String;
    return-object p0
.end method
.method public static store([Ljava/lang/CharSequence;Ljava/lang/String;)V
    .registers 3
    const/4 v0, 0x0
    aput-object p1, p0, v0
    return-void
.end method
