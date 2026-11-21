# A bridge overriding a method of a superclass written without type arguments, in a
# class declared with them for an interface: it stays.
.class public abstract Lt/smali/Bridged5;
.super Lt/smali/Bridged5Base;
.implements Ljava/lang/Comparable;

.annotation system Ldalvik/annotation/Signature;
    value = {
        "Lt/smali/Bridged5Base;",
        "Ljava/lang/Comparable<",
        "Lt/smali/Bridged5;",
        ">;"
    }
.end annotation

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Lt/smali/Bridged5Base;-><init>()V
    return-void
.end method

.method public take(Ljava/lang/String;)V
    .registers 2
    return-void
.end method

.method public bridge synthetic take(Ljava/lang/Object;)V
    .registers 2
    check-cast p1, Ljava/lang/String;
    invoke-virtual {p0, p1}, Lt/smali/Bridged5;->take(Ljava/lang/String;)V
    return-void
.end method
