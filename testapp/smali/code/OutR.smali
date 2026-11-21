# Its outer instance read before super(...): Out.this.
.class Lt/smali/Out$R;
.super Lt/smali/OutBase;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Out;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x0
    name = "R"
.end annotation

.field final synthetic this$0:Lt/smali/Out;

.method constructor <init>(Lt/smali/Out;)V
    .registers 3
    iput-object p1, p0, Lt/smali/Out$R;->this$0:Lt/smali/Out;
    invoke-virtual {p1}, Lt/smali/Out;->size()I
    move-result p1
    invoke-direct {p0, p1}, Lt/smali/OutBase;-><init>(I)V
    return-void
.end method
