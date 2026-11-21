# A subclass reading a field of its own of the same name: written as inner.
.class Lt/smali/Out$J;
.super Ljava/lang/Object;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Out;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x0
    name = "J"
.end annotation

.field final synthetic this$0:Lt/smali/Out;

.method constructor <init>(Lt/smali/Out;)V
    .registers 2
    iput-object p1, p0, Lt/smali/Out$J;->this$0:Lt/smali/Out;
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
