# An interface whose static block calls its own static method (which could read a field
# the block set): left as it is.
.class public interface abstract Lt/smali/IfInit2;
.super Ljava/lang/Object;
.field public static final D:Ljava/lang/String;
.method public static mk()Ljava/lang/String;
    .registers 1
    const-string v0, "d"
    return-object v0
.end method
.method static constructor <clinit>()V
    .registers 1
    invoke-static {}, Lt/smali/IfInit2;->mk()Ljava/lang/String;
    move-result-object v0
    sput-object v0, Lt/smali/IfInit2;->D:Ljava/lang/String;
    return-void
.end method
