# A subclass of J with a field of its own named as J's, read through its name.
.class Lt/smali/Out$F;
.super Lt/smali/Out$J;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Out;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x0
    name = "F"
.end annotation

.field final synthetic this$0:Lt/smali/Out;

.method constructor <init>(Lt/smali/Out;)V
    .registers 2
    invoke-direct {p0, p1}, Lt/smali/Out$J;-><init>(Lt/smali/Out;)V
    iput-object p1, p0, Lt/smali/Out$F;->this$0:Lt/smali/Out;
    return-void
.end method

.method get()Ljava/lang/Object;
    .registers 2
    iget-object v0, p0, Lt/smali/Out$F;->this$0:Lt/smali/Out;
    return-object v0
.end method
