# A cast Java does not take from the value's type goes through Object: an interface to a
# final class not implementing it, a final class to an interface it does not implement,
# two unrelated classes, an array to a class; others as they are: an interface to a class
# not final, two interfaces, a class to an interface it may have below, a downcast, a class
# not known.
.class public Lt/smali/CastVia;
.super Ljava/lang/Object;
.method public static a(Ljava/lang/Runnable;)Ljava/lang/String;
    .registers 1
    check-cast p0, Ljava/lang/String;
    return-object p0
.end method
.method public static b(Ljava/lang/String;)Ljava/lang/Runnable;
    .registers 1
    check-cast p0, Ljava/lang/Runnable;
    return-object p0
.end method
.method public static c(Ljava/lang/Number;)Ljava/lang/String;
    .registers 1
    check-cast p0, Ljava/lang/String;
    return-object p0
.end method
.method public static d([Ljava/lang/Object;)Ljava/lang/String;
    .registers 1
    check-cast p0, Ljava/lang/String;
    return-object p0
.end method
.method public static e(Ljava/lang/Runnable;)Ljava/lang/Thread;
    .registers 1
    check-cast p0, Ljava/lang/Thread;
    return-object p0
.end method
.method public static f(Ljava/lang/Runnable;)Ljava/lang/Comparable;
    .registers 1
    check-cast p0, Ljava/lang/Comparable;
    return-object p0
.end method
.method public static g(Ljava/lang/Number;)Ljava/lang/Comparable;
    .registers 1
    check-cast p0, Ljava/lang/Comparable;
    return-object p0
.end method
.method public static h(Ljava/lang/Number;)Ljava/lang/Integer;
    .registers 1
    check-cast p0, Ljava/lang/Integer;
    return-object p0
.end method
.method public static i(Lt/smali/Missing;)Ljava/lang/String;
    .registers 1
    check-cast p0, Ljava/lang/String;
    return-object p0
.end method
.method public static j([Ljava/lang/String;)[Ljava/lang/Integer;
    .registers 1
    check-cast p0, [Ljava/lang/Integer;
    return-object p0
.end method
.method public static k([I)[J
    .registers 1
    check-cast p0, [J
    return-object p0
.end method
.method public static l(Ljava/lang/String;)Ljava/lang/CharSequence;
    .registers 1
    check-cast p0, Ljava/lang/CharSequence;
    return-object p0
.end method
.method public static m(Ljava/lang/Integer;)Ljava/lang/Number;
    .registers 1
    check-cast p0, Ljava/lang/Number;
    return-object p0
.end method
.method public static n(Lt/smali/CastViaU;)Ljava/lang/Thread;
    .registers 1
    check-cast p0, Ljava/lang/Thread;
    return-object p0
.end method
