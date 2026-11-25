.class Lt/smali/BareOut$In;
.super Ljava/lang/Object;

.field final synthetic this$0:Lt/smali/BareOut;

.method constructor <init>(Lt/smali/BareOut;)V
    .registers 2
    iput-object p1, p0, Lt/smali/BareOut$In;->this$0:Lt/smali/BareOut;
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method get()I
    .registers 2
    iget-object v0, p0, Lt/smali/BareOut$In;->this$0:Lt/smali/BareOut;
    iget v0, v0, Lt/smali/BareOut;->n:I
    return v0
.end method
