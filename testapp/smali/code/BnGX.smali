.class Lt/smali/BnG$X;
.super Ljava/lang/Object;
.field v:Ljava/lang/Object;
.annotation system Ldalvik/annotation/Signature;
    value = { "TT;" }
.end annotation
.end field
.method constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method get()Ljava/lang/Object;
    .annotation system Ldalvik/annotation/Signature;
        value = { "()TT;" }
    .end annotation
    .registers 2
    iget-object v0, p0, Lt/smali/BnG$X;->v:Ljava/lang/Object;
    return-object v0
.end method
