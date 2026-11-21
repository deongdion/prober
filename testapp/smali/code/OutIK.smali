# A class in an interface: left as it is.
.class Lt/smali/OutI$K;
.super Ljava/lang/Object;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/OutI;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x0
    name = "K"
.end annotation

.field final synthetic this$0:Lt/smali/OutI;

.method constructor <init>(Lt/smali/OutI;)V
    .registers 2
    iput-object p1, p0, Lt/smali/OutI$K;->this$0:Lt/smali/OutI;
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
