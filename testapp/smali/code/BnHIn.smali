.class Lt/smali/BnH$In;
.super Ljava/lang/Object;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/BnH;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x0
    name = "In"
.end annotation

.field final synthetic this$0:Lt/smali/BnH;

.method constructor <init>(Lt/smali/BnH;)V
    .registers 2
    iput-object p1, p0, Lt/smali/BnH$In;->this$0:Lt/smali/BnH;
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method mkX()Ljava/lang/Object;
    .registers 2
    new-instance v0, Lt/smali/BnH$X;
    invoke-direct {v0}, Lt/smali/BnH$X;-><init>()V
    return-object v0
.end method
