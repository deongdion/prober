# Reading its superclass's outer instance field through its own name.
.class Lt/smali/Out$V;
.super Lt/smali/Out$H;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Out;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x0
    name = "V"
.end annotation


.method constructor <init>(Lt/smali/Out;)V
    .registers 2
    invoke-direct {p0, p1}, Lt/smali/Out$H;-><init>(Lt/smali/Out;)V
    return-void
.end method

.method get()Ljava/lang/Object;
    .registers 2
    iget-object v0, p0, Lt/smali/Out$V;->this$0:Lt/smali/Out;
    return-object v0
.end method
