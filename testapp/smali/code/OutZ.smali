# Its parameter holding another value too: a variable of its own.
.class Lt/smali/Out$Z;
.super Ljava/lang/Object;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Out;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x0
    name = "Z"
.end annotation

.field final synthetic this$0:Lt/smali/Out;

.method constructor <init>(Lt/smali/Out;Lt/smali/Out;)V
    .registers 3
    iput-object p1, p0, Lt/smali/Out$Z;->this$0:Lt/smali/Out;
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    if-eqz p2, :keep
    move-object p1, p2
    :keep
    invoke-virtual {p1}, Lt/smali/Out;->size()I
    return-void
.end method
