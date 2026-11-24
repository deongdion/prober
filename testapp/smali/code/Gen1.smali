.class final Lt/smali/Gen$1;
.super Ljava/lang/Object;
.implements Ljava/util/function/Supplier;
.annotation system Ldalvik/annotation/Signature;
    value = {
        "Ljava/lang/Object;",
        "Ljava/util/function/Supplier<",
        "TR;",
        ">;"
    }
.end annotation
.annotation system Ldalvik/annotation/EnclosingMethod;
    value = Lt/smali/Gen;->run(Ljava/util/List;)Ljava/lang/Object;
.end annotation
.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x18
    name = null
.end annotation
.field final list:Ljava/util/List;
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "Ljava/util/List<",
            "TR;",
            ">;"
        }
    .end annotation
.end field
.method constructor <init>(Ljava/util/List;)V
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(",
            "Ljava/util/List<",
            "TR;",
            ">;)V"
        }
    .end annotation
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    iput-object p1, p0, Lt/smali/Gen$1;->list:Ljava/util/List;
    return-void
.end method
.method public get()Ljava/lang/Object;
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "()TR;"
        }
    .end annotation
    iget-object v0, p0, Lt/smali/Gen$1;->list:Ljava/util/List;
    const/4 v1, 0x0
    invoke-interface {v0, v1}, Ljava/util/List;->get(I)Ljava/lang/Object;
    move-result-object v0
    return-object v0
.end method
.method public all()Ljava/util/List;
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "()",
            "Ljava/util/List<",
            "TR;",
            ">;"
        }
    .end annotation
    iget-object v0, p0, Lt/smali/Gen$1;->list:Ljava/util/List;
    return-object v0
.end method
.method public id(Ljava/lang/Object;)Ljava/lang/Object;
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "<R:",
            "Ljava/lang/Object;",
            ">(TR;)TR;"
        }
    .end annotation
    return-object p1
.end method
