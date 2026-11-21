# The parameter written before it is handed on to this(...): left as it is.
.class Lt/smali/Out$E;
.super Ljava/lang/Object;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Out;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x0
    name = "E"
.end annotation

.field final synthetic this$0:Lt/smali/Out;

.method constructor <init>(Lt/smali/Out;)V
    .registers 3
    const/4 v0, 4
    const/4 p1, 0
    invoke-direct {p0, p1, v0}, Lt/smali/Out$E;-><init>(Lt/smali/Out;I)V
    return-void
.end method

.method constructor <init>(Lt/smali/Out;I)V
    .registers 3
    iput-object p1, p0, Lt/smali/Out$E;->this$0:Lt/smali/Out;
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
