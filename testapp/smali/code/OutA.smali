# An inner class: its outer instance implicit.
.class Lt/smali/Out$A;
.super Ljava/lang/Object;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Out;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x0
    name = "A"
.end annotation

.field final synthetic this$0:Lt/smali/Out;

.method constructor <init>(Lt/smali/Out;)V
    .registers 2
    iput-object p1, p0, Lt/smali/Out$A;->this$0:Lt/smali/Out;
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method get()Ljava/lang/Object;
    .registers 2
    iget-object v0, p0, Lt/smali/Out$A;->this$0:Lt/smali/Out;
    return-object v0
.end method
