.class Lt/smali/BnV$X;
.super Ljava/lang/Object;

.annotation system Ldalvik/annotation/Signature;
    value = { "<U:", "Ljava/lang/Object;", ">", "Ljava/lang/Object;" }
.end annotation

.field v:Ljava/util/List;
.annotation system Ldalvik/annotation/Signature;
    value = { "Ljava/util/List<", "Ljava/lang/String;", ">;" }
.end annotation
.end field

.field u:Ljava/lang/Object;
.annotation system Ldalvik/annotation/Signature;
    value = { "TU;" }
.end annotation
.end field

.method constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method get(Ljava/lang/Object;)Ljava/lang/Object;
    .annotation system Ldalvik/annotation/Signature;
        value = { "<W:", "Ljava/lang/Object;", ">(TW;)TU;" }
    .end annotation
    .registers 3
    iget-object v0, p0, Lt/smali/BnV$X;->u:Ljava/lang/Object;
    return-object v0
.end method
