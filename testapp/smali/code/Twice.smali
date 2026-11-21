# this(name, ordinal, name): the name read again, left as it is.
.class public final enum Lt/smali/Twice;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Twice;
.field private static final synthetic $VALUES:[Lt/smali/Twice;
.field public static LAST:Ljava/lang/Object;

.method static constructor <clinit>()V
    .registers 3
    new-instance v0, Lt/smali/Twice;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Twice;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Twice;->ONE:Lt/smali/Twice;
    filled-new-array {v0}, [Lt/smali/Twice;
    move-result-object v0
    sput-object v0, Lt/smali/Twice;->$VALUES:[Lt/smali/Twice;

    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2, p1}, Lt/smali/Twice;-><init>(Ljava/lang/String;ILjava/lang/Object;)V
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;ILjava/lang/Object;)V
    .registers 4
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    sput-object p3, Lt/smali/Twice;->LAST:Ljava/lang/Object;
    return-void
.end method

.method public static values()[Lt/smali/Twice;
    .registers 1
    sget-object v0, Lt/smali/Twice;->$VALUES:[Lt/smali/Twice;
    invoke-virtual {v0}, [Lt/smali/Twice;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Twice;
    return-object v0
.end method
