# Marked static, yet keeping its outer instance: written as an inner class.
.class Lt/smali/Out$S;
.super Ljava/lang/Object;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Out;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x8
    name = "S"
.end annotation

.field final synthetic this$0:Lt/smali/Out;

.method constructor <init>(Lt/smali/Out;)V
    .registers 2
    iput-object p1, p0, Lt/smali/Out$S;->this$0:Lt/smali/Out;
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
