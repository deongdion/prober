# (review 221) A cast through Object where the package has a class named Object.
.class public Lt/obj/Cast;
.super Ljava/lang/Object;
.method public static a(Ljava/lang/Runnable;)Ljava/lang/String;
    .registers 1
    check-cast p0, Ljava/lang/String;
    return-object p0
.end method
