# A local class declaring a type variable named as its enclosing method's: its own.
.class final Lt/smali/Gen$2;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/Signature;
    value = {
        "<R:",
        "Ljava/lang/Object;",
        ">",
        "Ljava/lang/Object;"
    }
.end annotation
.annotation system Ldalvik/annotation/EnclosingMethod;
    value = Lt/smali/Gen;->make()Ljava/lang/Object;
.end annotation
.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x18
    name = null
.end annotation
.field own:Ljava/util/List;
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "Ljava/util/List<",
            "TR;",
            ">;"
        }
    .end annotation
.end field
.method constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
