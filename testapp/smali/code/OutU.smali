# One constructor handing super(...) another outer instance: that one passed.
.class Lt/smali/Out$U;
.super Lt/smali/Out$A;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Out;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x0
    name = "U"
.end annotation

.field final synthetic this$0:Lt/smali/Out;

.method constructor <init>(Lt/smali/Out;)V
    .registers 2
    iput-object p1, p0, Lt/smali/Out$U;->this$0:Lt/smali/Out;
    invoke-direct {p0, p1}, Lt/smali/Out$A;-><init>(Lt/smali/Out;)V
    return-void
.end method

.method constructor <init>(Lt/smali/Out;Lt/smali/Out;)V
    .registers 3
    iput-object p1, p0, Lt/smali/Out$U;->this$0:Lt/smali/Out;
    invoke-direct {p0, p2}, Lt/smali/Out$A;-><init>(Lt/smali/Out;)V
    return-void
.end method
