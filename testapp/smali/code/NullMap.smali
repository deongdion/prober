# `null` to an overload a platform superclass declares taking type variables (`put(K, V)`
# of `HashMap`), called through the app class: bare (the superclass's type arguments are
# not looked at; extending a raw one, `(Object) null` would be needed); to the app's own
# overload: cast.
.class public Lt/smali/NullMap;
.super Ljava/util/HashMap;

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/util/HashMap;-><init>()V
    return-void
.end method

.method public put(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;
    .registers 3
    const/4 v0, 0x0
    return-object v0
.end method

.method public static use(Lt/smali/NullMap;)V
    .registers 3
    const/4 v0, 0x0
    invoke-virtual {p0, v0, v0}, Lt/smali/NullMap;->put(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;
    invoke-virtual {p0, v0, v0}, Lt/smali/NullMap;->put(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;
    return-void
.end method
