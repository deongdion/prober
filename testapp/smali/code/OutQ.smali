# The field read into the parameter, not stored: left as it is.
.class Lt/smali/Out$Q;
.super Ljava/lang/Object;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Out;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x0
    name = "Q"
.end annotation

.field final synthetic this$0:Lt/smali/Out;

.method constructor <init>(Lt/smali/Out;)V
    .registers 2
    iget-object p1, p0, Lt/smali/Out$Q;->this$0:Lt/smali/Out;
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
