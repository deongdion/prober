# (review 221) An enum with constant bodies (no ACC_FINAL): Java lets nothing else extend it,
# so a cast to an interface it does not implement goes through Object.
.class public abstract enum Lt/smali/CastEnum;
.super Ljava/lang/Enum;
.method public static a(Lt/smali/CastEnum;)Ljava/lang/Runnable;
    .registers 1
    check-cast p0, Ljava/lang/Runnable;
    return-object p0
.end method
