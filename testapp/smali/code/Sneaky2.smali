# A class with a method of the helper's name: its throws are left as they are.
.class public Lt/smali/Sneaky2;
.super Ljava/lang/Object;
.method public static $sneakyThrow()V
    .registers 0
    return-void
.end method
.method public static boom(Ljava/lang/Throwable;)V
    .registers 1
    throw p0
.end method
