# A first parameter of another type: left as it is.
.class Lt/smali/Out$Y;
.super Ljava/lang/Object;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Out;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x0
    name = "Y"
.end annotation

.field final synthetic this$0:Lt/smali/Out;

.method constructor <init>(Ljava/lang/Object;)V
    .registers 2
    iput-object p1, p0, Lt/smali/Out$Y;->this$0:Lt/smali/Out;
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
