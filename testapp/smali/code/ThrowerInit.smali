# A static initializer calling a method declaring a checked exception: enclosed, as an
# initializer may throw none; in an interface too, its block still moved.
.class public interface abstract Lt/smali/ThrowerInit;
.super Ljava/lang/Object;
.field public static final S:Ljava/io/InputStream;
.method static constructor <clinit>()V
    .registers 2
    new-instance v0, Ljava/io/FileInputStream;
    const-string v1, "f"
    invoke-direct {v0, v1}, Ljava/io/FileInputStream;-><init>(Ljava/lang/String;)V
    sput-object v0, Lt/smali/ThrowerInit;->S:Ljava/io/InputStream;
    return-void
.end method
