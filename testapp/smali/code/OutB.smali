# An inner class extending one of the same outer class: the outer instance handed on by Java.
.class Lt/smali/Out$B;
.super Lt/smali/Out$A;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Out;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x0
    name = "B"
.end annotation

.field final synthetic this$0:Lt/smali/Out;

.method constructor <init>(Lt/smali/Out;)V
    .registers 2
    iput-object p1, p0, Lt/smali/Out$B;->this$0:Lt/smali/Out;
    invoke-direct {p0, p1}, Lt/smali/Out$A;-><init>(Lt/smali/Out;)V
    return-void
.end method
