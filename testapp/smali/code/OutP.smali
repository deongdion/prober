# Extending an inner class left as it is: the outer instance passed as Out.this.
.class Lt/smali/Out$P;
.super Lt/smali/Out$L;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Out;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x0
    name = "P"
.end annotation

.field final synthetic this$0:Lt/smali/Out;

.method constructor <init>(Lt/smali/Out;)V
    .registers 2
    iput-object p1, p0, Lt/smali/Out$P;->this$0:Lt/smali/Out;
    invoke-direct {p0, p1}, Lt/smali/Out$L;-><init>(Lt/smali/Out;)V
    return-void
.end method
