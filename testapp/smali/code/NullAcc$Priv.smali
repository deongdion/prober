# A member class of NullAcc.
.class Lt/smali/NullAcc$Priv;
.super Ljava/lang/Object;
.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/NullAcc;
.end annotation
.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x2
    name = "Priv"
.end annotation
.annotation system Ldalvik/annotation/MemberClasses;
    value = { Lt/smali/NullAcc$Priv$Deep; }
.end annotation

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
