# A synthetic constructor (its null argument of another class) also called by another method: left as it is.
.class public abstract enum Lt/smali/Called;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Called;
.field public static final enum TWO:Lt/smali/Called;
.field private static final synthetic $VALUES:[Lt/smali/Called;

.method static constructor <clinit>()V
    .registers 4
    new-instance v0, Lt/smali/Called$1;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Called$1;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Called;->ONE:Lt/smali/Called;
    new-instance v0, Lt/smali/Called;
    const-string v1, "TWO"
    const/4 v2, 1
    invoke-direct {v0, v1, v2}, Lt/smali/Called;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Called;->TWO:Lt/smali/Called;
    sget-object v1, Lt/smali/Called;->ONE:Lt/smali/Called;
    filled-new-array {v1, v0}, [Lt/smali/Called;
    move-result-object v0
    sput-object v0, Lt/smali/Called;->$VALUES:[Lt/smali/Called;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method synthetic constructor <init>(Ljava/lang/String;ILt/smali/CalledMark;)V
    .registers 4
    invoke-direct {p0, p1, p2}, Lt/smali/Called;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Called;
    .registers 1
    sget-object v0, Lt/smali/Called;->$VALUES:[Lt/smali/Called;
    invoke-virtual {v0}, [Lt/smali/Called;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Called;
    return-object v0
.end method

.method static helper()Ljava/lang/String;
    .registers 1
    const-string v0, "h"
    return-object v0
.end method

.method public describe()Ljava/lang/String;
    .registers 2
    const-string v0, "plain"
    return-object v0
.end method

.method static make()Lt/smali/Called;
    .registers 4
    new-instance v0, Lt/smali/Called;
    const-string v1, "X"
    const/4 v2, 5
    const/4 v3, 0
    invoke-direct {v0, v1, v2, v3}, Lt/smali/Called;-><init>(Ljava/lang/String;ILt/smali/CalledMark;)V
    return-object v0
.end method
