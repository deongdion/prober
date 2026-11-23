# A check before a platform superclass's constructor: run by a static method from in the call.
.class public Lt/smali/Pro;
.super Ljava/lang/Exception;
.method public constructor <init>(Ljava/lang/String;I)V
    .registers 4
    const-string v0, "message"
    invoke-static {p1, v0}, Ljava/util/Objects;->requireNonNull(Ljava/lang/Object;Ljava/lang/String;)Ljava/lang/Object;
    invoke-direct {p0, p1}, Ljava/lang/Exception;-><init>(Ljava/lang/String;)V
    return-void
.end method
