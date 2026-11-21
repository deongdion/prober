# A bridge calling a method its class does not declare (moved up by a shrinker): it stays.
.class public abstract Lt/smali/Bridged4;
.super Ljava/lang/Object;
.implements Ljava/util/function/Consumer;

.annotation system Ldalvik/annotation/Signature;
    value = {
        "Ljava/lang/Object;",
        "Ljava/util/function/Consumer<",
        "Ljava/lang/String;",
        ">;"
    }
.end annotation

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public bridge synthetic accept(Ljava/lang/Object;)V
    .registers 2
    check-cast p1, Ljava/lang/String;
    invoke-virtual {p0, p1}, Lt/smali/Bridged4;->accept(Ljava/lang/String;)V
    return-void
.end method
